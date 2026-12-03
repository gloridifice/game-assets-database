use super::*;
use anyhow::bail;
use serde_json::{Value, json};
use std::{
    io::{Read, Seek, Write},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};
use uuid::Uuid;

const SCRIPT: &str = include_str!("blender_worker.py");
const RESTART_EVERY: u16 = 64;
const JOB_TIMEOUT: Duration = Duration::from_secs(120);

struct Blender {
    child: Child,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
    script: tempfile::TempDir,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    jobs: u16,
}

impl Blender {
    async fn start(directory: &Path) -> Result<Self> {
        let executable = std::env::var_os("GAME_DATABASE_BLENDER")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let installed =
                    PathBuf::from(r"C:\Program Files\Blender Foundation\Blender 5.0\blender.exe");
                if cfg!(windows) && installed.is_file() {
                    installed
                } else {
                    PathBuf::from("blender")
                }
            });
        let script = tempfile::tempdir()?;
        let script_path = script.path().join("worker.py");
        fs::write(&script_path, SCRIPT)?;
        let mut command = Command::new(executable);
        command
            .args([
                "--background",
                "--factory-startup",
                "--disable-autoexec",
                "--python-exit-code",
                "1",
                "-t",
                "2",
                "--python",
            ])
            .arg(script_path)
            .current_dir(script.path())
            .env("BLENDER_USER_RESOURCES", script.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(fs::File::create(
                script.path().join("stderr.log"),
            )?))
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = command
            .spawn()
            .context("Cannot launch Blender (set GAME_DATABASE_BLENDER)")?;
        #[cfg(windows)]
        let job = restrict(&child).context("Cannot set Blender resource limits")?;
        let input = child.stdin.take().context("Blender stdin unavailable")?;
        let output = BufReader::new(child.stdout.take().context("Blender stdout unavailable")?);
        let mut worker = Self {
            child,
            #[cfg(windows)]
            _job: job,
            script,
            input,
            output,
            jobs: 0,
        };
        let hello = timeout(JOB_TIMEOUT, worker.reply())
            .await
            .context("Blender startup timed out")??;
        let version = hello["version"]
            .as_str()
            .context("Invalid Blender greeting")?;
        ensure!(
            version.split('.').next() == Some("5"),
            "Blender 5.x is required (found {version})"
        );
        let probe = tempfile::tempdir_in(directory)?;
        let output = probe.path().join("probe.glb");
        let check = worker
            .request(json!({"probe":true,"output":local_path(&output)}))
            .await?;
        ensure!(
            check.get("error").is_none(),
            "Blender preflight failed: {}",
            check["error"]
        );
        glb::validate(&output).context("Blender preflight emitted invalid GLB")?;
        Ok(worker)
    }

    async fn reply(&mut self) -> Result<Value> {
        let mut line = Vec::new();
        loop {
            line.clear();
            let n = (&mut self.output)
                .take(4 * 1024 * 1024)
                .read_until(b'\n', &mut line)
                .await?;
            if n == 0 {
                break;
            }
            ensure!(line.ends_with(b"\n"), "Unexpected Blender output");
            if let Some(message) = line.strip_prefix(b"ATLAS_GLB ") {
                return Ok(serde_json::from_slice(message)?);
            }
        }
        let status = self.child.try_wait()?;
        let mut tail = Vec::new();
        let mut stderr = fs::File::open(self.script.path().join("stderr.log"))?;
        let len = stderr.metadata()?.len();
        stderr.seek(std::io::SeekFrom::Start(len.saturating_sub(3000)))?;
        stderr.take(3000).read_to_end(&mut tail)?;
        bail!(
            "Blender process exited without a result ({status:?}): {}",
            String::from_utf8_lossy(&tail).trim()
        )
    }

    async fn request(&mut self, req: Value) -> Result<Value> {
        let mut message = serde_json::to_vec(&req)?;
        message.push(b'\n');
        timeout(JOB_TIMEOUT, async {
            self.input.write_all(&message).await?;
            self.input.flush().await?;
            self.reply().await
        })
        .await
        .context("Blender request timed out")?
    }
}

pub(super) struct Worker {
    pub directory: PathBuf,
    _lock: fs::File,
    blender: Option<Blender>,
}

impl Worker {
    pub fn open(data: &Path) -> Result<Self> {
        match fs::create_dir(data.join(DIR)) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e.into()),
        }
        let directory = managed_directory(data)?;
        let lock_path = directory.join("worker.lock");
        if lock_path.try_exists()? {
            Stamp::current(&lock_path)?;
        }
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        lock.try_lock()
            .context("Another GLB worker is active for this catalog")?;
        // Staging is per job. On process loss nothing in staging was advertised.
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            if entry.file_type()?.is_dir()
                && entry.file_name().to_string_lossy().starts_with("job-")
                && !is_reparse(&entry.path())?
            {
                fs::remove_dir_all(entry.path())?;
            }
        }
        Ok(Self {
            directory,
            _lock: lock,
            blender: None,
        })
    }

    pub async fn preflight(&mut self) -> Result<()> {
        if self
            .blender
            .as_ref()
            .is_none_or(|b| b.jobs >= RESTART_EVERY)
        {
            self.blender.take();
            self.blender = Some(Blender::start(&self.directory).await?);
        }
        Ok(())
    }

    pub async fn recover(&self, db: &SqlitePool) -> Result<()> {
        sqlx::query("UPDATE model_glb_derivatives SET state='pending' WHERE state='running'")
            .execute(db)
            .await?;
        Ok(())
    }

    pub async fn run_one(&mut self, db: &SqlitePool, catalog: Catalog, id: i64) -> Result<Outcome> {
        let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
        let active: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT EXISTS(SELECT 1 FROM {} WHERE id=? AND kind='model' AND format IN {FORMATS} AND coalesce(json_extract(metadata,'$.status'),'')<>'missing')",catalog.active)))
            .bind(id).fetch_one(&mut *tx).await?;
        if !active {
            return Ok(Outcome::Skipped);
        }
        let old_key: Option<String> = sqlx::query_scalar("UPDATE model_glb_derivatives SET state='running' WHERE asset_id=? AND state='pending' RETURNING file_key")
            .bind(id).fetch_optional(&mut *tx).await?.flatten();
        let state: Option<String> =
            sqlx::query_scalar("SELECT state FROM model_glb_derivatives WHERE asset_id=?")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        if state.as_deref() != Some("running") {
            return Ok(Outcome::Skipped);
        }
        let src = source(&mut tx, catalog, id).await?;
        tx.commit().await?;
        let Some(src) = src else {
            fail(db, id, "No rooted registered model primary").await?;
            return Ok(Outcome::Failed("No rooted registered model primary".into()));
        };
        let temp = tempfile::Builder::new()
            .prefix("job-")
            .tempdir_in(&self.directory)?;
        let output = temp.path().join("result.glb");
        let converted = self.convert(&src, &output).await?;
        let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
        let still_current = source(&mut tx, catalog, id)
            .await?
            .is_some_and(|s| s.revision == src.revision);
        if !still_current {
            sqlx::query("UPDATE model_glb_derivatives SET state='pending' WHERE asset_id=? AND state='running'").bind(id).execute(&mut *tx).await?;
            tx.commit().await?;
            return Ok(Outcome::Skipped);
        }
        match converted {
            Conversion::Failure(reason) => {
                sqlx::query("UPDATE model_glb_derivatives SET state='failed',revision=?,error=? WHERE asset_id=? AND state='running'")
                    .bind(&src.revision).bind(&reason).bind(id).execute(&mut *tx).await?;
                tx.commit().await?;
                Ok(Outcome::Failed(reason))
            }
            Conversion::Ready {
                inputs,
                checksum,
                size,
            } => {
                if !inputs.iter().all(Stamp::matches) {
                    sqlx::query("UPDATE model_glb_derivatives SET state='pending' WHERE asset_id=? AND state='running'").bind(id).execute(&mut *tx).await?;
                    tx.commit().await?;
                    return Ok(Outcome::Skipped);
                }
                let mut key = None;
                if src.format != "glb" {
                    let name = format!("{id}-{}.glb", Uuid::new_v4().simple());
                    let file = std::fs::OpenOptions::new().write(true).open(&output)?;
                    file.sync_all()?;
                    drop(file);
                    fs::rename(&output, self.directory.join(&name))
                        .context("Cannot publish validated GLB")?;
                    key = Some(name);
                }
                sqlx::query("UPDATE model_glb_derivatives SET state='ready',revision=?,inputs=?,file_key=?,checksum=?,size_bytes=?,error=NULL WHERE asset_id=? AND state='running'")
                    .bind(&src.revision).bind(serde_json::to_string(&inputs)?).bind(key).bind(checksum).bind(size as i64).bind(id).execute(&mut *tx).await?;
                tx.commit().await?;
                if let Some(old) = old_key.filter(|key| owns_key(id, key)) {
                    let _ = fs::remove_file(self.directory.join(old));
                }
                Ok(Outcome::Ready)
            }
        }
    }

    async fn convert(&mut self, src: &Source, output: &Path) -> Result<Conversion> {
        let primary = match verify_source(src) {
            Ok(stamp) => stamp,
            Err(e) => return Ok(Conversion::Failure(format!("{e:#}"))),
        };
        let inputs = if src.format == "glb" {
            vec![primary.clone()]
        } else {
            self.preflight().await?;
            let expanded = if src.format == "blend" {
                match prepare_blend(&src.path, output.with_file_name("expanded.blend")) {
                    Ok(path) => path,
                    Err(e)
                        if e.downcast_ref::<std::io::Error>().is_some_and(|e| {
                            matches!(
                                e.kind(),
                                std::io::ErrorKind::StorageFull
                                    | std::io::ErrorKind::PermissionDenied
                            )
                        }) =>
                    {
                        return Err(e);
                    }
                    Err(e) => return Ok(Conversion::Failure(format!("{e:#}"))),
                }
            } else {
                None
            };
            let blender = self.blender.as_mut().unwrap();
            let response = blender.request(json!({"format":src.format,"path":local_path(&src.path),"root":local_path(&src.root),"output":local_path(output),"expanded":expanded.as_deref().map(local_path)})).await?;
            blender.jobs += 1;
            if let Some(error) = response["error"].as_str() {
                ensure!(
                    response["operational"] != true,
                    "Blender storage/permission failure: {error}"
                );
                return Ok(Conversion::Failure(error.into()));
            }
            let inputs: Vec<Stamp> = serde_json::from_value(response["inputs"].clone())?;
            ensure!(
                inputs
                    .first()
                    .is_some_and(|s| same_path(Path::new(&s.0), &src.path)
                        && s.1 == primary.1
                        && s.2 == primary.2),
                "Blender input changed before read"
            );
            inputs
        };
        let file = if src.format == "glb" {
            &src.path
        } else {
            output
        };
        if let Err(e) = glb::validate(file) {
            return Ok(Conversion::Failure(format!("{e:#}")));
        }
        Ok(Conversion::Ready {
            inputs,
            checksum: digest(file)?,
            size: file.metadata()?.len(),
        })
    }
}

fn prepare_blend(original: &Path, expanded: PathBuf) -> Result<Option<PathBuf>> {
    let mut source = fs::File::open(original)?;
    let mut head = [0; 7];
    source
        .read_exact(&mut head)
        .context("Truncated Blender source")?;
    source.rewind()?;
    let reader: Box<dyn Read> = if &head == b"BLENDER" {
        return Ok(None);
    } else if head.starts_with(b"\x28\xb5\x2f\xfd") {
        let mut decoder = zstd::stream::read::Decoder::new(source)?;
        decoder.window_log_max(27)?;
        Box::new(decoder)
    } else if head.starts_with(b"\x1f\x8b") {
        Box::new(flate2::read::MultiGzDecoder::new(source))
    } else {
        bail!("Unrecognized Blender source header");
    };
    let mut target = fs::File::create_new(&expanded)?;
    let size = std::io::copy(&mut reader.take(glb::MAX_BYTES + 1), &mut target)?;
    ensure!(
        size <= glb::MAX_BYTES,
        "Expanded Blender source exceeds conversion limit"
    );
    Ok(Some(expanded))
}

#[cfg(windows)]
fn restrict(child: &Child) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::System::JobObjects::*;
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    let handle = unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(raw) };
    let mut spec = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    spec.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    spec.BasicLimitInformation.ActiveProcessLimit = 1;
    spec.ProcessMemoryLimit = 2 * 1024 * 1024 * 1024;
    let process = child
        .raw_handle()
        .context("Blender process handle is unavailable")?;
    if unsafe {
        SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&raw const spec).cast(),
            size_of_val(&spec) as u32,
        )
    } == 0
        || unsafe { AssignProcessToJobObject(raw, process) } == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(handle)
}

fn is_reparse(path: &Path) -> Result<bool> {
    let info = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        Ok(info.file_attributes() & 0x400 != 0)
    }
    #[cfg(not(windows))]
    Ok(info.is_symlink())
}

async fn fail(db: &SqlitePool, id: i64, reason: &str) -> Result<()> {
    sqlx::query("UPDATE model_glb_derivatives SET state='failed',error=? WHERE state='running' AND asset_id=?").bind(reason).bind(id).execute(db).await?;
    Ok(())
}

enum Conversion {
    Ready {
        inputs: Vec<Stamp>,
        checksum: String,
        size: u64,
    },
    Failure(String),
}
pub(super) enum Outcome {
    Ready,
    Failed(String),
    Skipped,
}

/// Single-file scan roots watch the primary, not sibling MTLs, buffers or textures.
/// Sweep already-ready secondary inputs in small batches without enqueueing history.
async fn refresh_secondary(db: &SqlitePool, after: &mut i64) -> Result<()> {
    let rows: Vec<(i64, String)> = sqlx::query_as("SELECT d.asset_id,d.inputs FROM model_glb_derivatives d JOIN active_assets a ON a.id=d.asset_id WHERE d.state='ready' AND json_array_length(d.inputs)>1 AND d.asset_id>? AND EXISTS(SELECT 1 FROM asset_files f JOIN index_sources r ON r.id=f.root_id WHERE f.asset_id=d.asset_id AND f.role='primary' AND r.single_file=1) ORDER BY d.asset_id LIMIT 64")
        .bind(*after).fetch_all(db).await?;
    *after = rows.last().map_or(0, |row| row.0);
    let changed = tokio::task::spawn_blocking(move || -> Result<_> {
        let mut changed = Vec::new();
        for (id, value) in rows {
            let inputs: Vec<Stamp> = serde_json::from_str(&value)?;
            if let Some((primary, deps)) = inputs.split_first()
                && primary.matches()
                && !deps.iter().all(Stamp::matches)
            {
                changed.push((id, value));
            }
        }
        Ok(changed)
    })
    .await??;
    for (id, value) in changed {
        sqlx::query("UPDATE model_glb_derivatives SET state='pending' WHERE asset_id=? AND state='ready' AND inputs=? AND asset_id IN (SELECT id FROM active_assets)")
            .bind(id).bind(value).execute(db).await?;
    }
    Ok(())
}

pub(super) async fn serve(db: &SqlitePool, data: &Path) -> Result<()> {
    let mut worker = Worker::open(data)?;
    worker.recover(db).await?;
    let mut consecutive = 0;
    let mut after = 0;
    loop {
        let ids: Vec<i64> = sqlx::query_scalar("SELECT d.asset_id FROM model_glb_derivatives d JOIN active_assets a ON a.id=d.asset_id WHERE d.state='pending' AND a.kind='model' AND a.format IN ('fbx','obj','gltf','blend','glb') AND coalesce(json_extract(a.metadata,'$.status'),'')<>'missing' ORDER BY a.format<>'glb',d.asset_id LIMIT 16").fetch_all(db).await?;
        if ids.is_empty() {
            refresh_secondary(db, &mut after).await?;
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        }
        for id in ids {
            match worker.run_one(db, Catalog::CURRENT, id).await? {
                Outcome::Failed(reason) => {
                    eprintln!("GLB {id}: {reason}");
                    consecutive += 1;
                    ensure!(
                        consecutive < 16,
                        "16 consecutive GLB failures; inspect converter logs before restarting"
                    );
                }
                Outcome::Ready => consecutive = 0,
                Outcome::Skipped => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    }
}

pub(super) fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().context("Missing progress directory")?)?;
    serde_json::to_writer_pretty(&mut temp, value)?;
    writeln!(temp)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}
