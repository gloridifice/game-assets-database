//! Explicit history operation. Intentionally never opens Store or runs its migrations.
use super::{
    converter::{Outcome, Worker, write_json},
    *,
};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Write,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Serialize, Deserialize)]
struct Plan {
    catalog: String,
    candidates: Vec<Candidate>,
}
#[derive(Serialize, Deserialize)]
struct Candidate {
    id: i64,
    format: String,
    name: String,
    preexisting: bool,
}
#[derive(Serialize, Deserialize)]
struct Pilot {
    time: u64,
    ids: Vec<i64>,
    formats: std::collections::BTreeSet<String>,
    blocked_formats: Vec<String>,
}

#[derive(Default, Serialize)]
struct Counts {
    total: usize,
    converted: usize,
    failed: usize,
    skipped: usize,
    pending: usize,
    running: usize,
    remaining: usize,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) async fn backfill(data: &Path, progress: &Path, mode: Option<&str>) -> Result<()> {
    ensure!(
        matches!(mode, None | Some("--pilot") | Some("--report")),
        "Expected --pilot or --report"
    );
    let data = data
        .canonicalize()
        .context("Existing data directory required")?;
    let db_path = data.join("catalog.sqlite3");
    ensure!(db_path.is_file(), "Existing catalog.sqlite3 required");
    fs::create_dir_all(progress)?;
    let progress = progress.canonicalize()?;
    ensure!(
        !progress.starts_with(&data),
        "Use a progress directory outside the catalog"
    );
    let db = SqlitePoolOptions::new()
        .max_connections(2)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&db_path)
                .read_only(mode == Some("--report"))
                .foreign_keys(true)
                .busy_timeout(Duration::from_secs(10)),
        )
        .await?;
    let view = Catalog::detect(&db).await?;
    let mut worker = if mode == Some("--report") {
        None
    } else {
        let mut worker = Worker::open(&data)?;
        worker.preflight().await?;
        sqlx::raw_sql(SCHEMA).execute(&db).await?;
        worker.recover(&db).await?;
        Some(worker)
    };
    let path = progress.join("plan.json");
    let identity = local_path(&db_path);
    let plan: Plan = if path.exists() {
        let plan: Plan = serde_json::from_reader(fs::File::open(&path)?)?;
        ensure!(
            plan.catalog == identity,
            "Progress belongs to another catalog"
        );
        plan
    } else {
        ensure!(mode != Some("--report"), "No saved history plan");
        let rows: Vec<(i64, String, String, bool)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT a.id,a.format,a.name,coalesce(d.state IN ('ready','failed'),0) FROM {} a LEFT JOIN model_glb_derivatives d ON a.id=d.asset_id WHERE a.kind='model' AND a.format IN ('fbx','obj','gltf','blend') AND coalesce(json_extract(a.metadata,'$.status'),'')<>'missing' ORDER BY a.format,a.id", view.active))).fetch_all(&db).await?;
        let plan = Plan {
            catalog: identity,
            candidates: rows
                .into_iter()
                .map(|(id, format, name, preexisting)| Candidate {
                    id,
                    format,
                    name,
                    preexisting,
                })
                .collect(),
        };
        write_json(&path, &plan)?;
        plan
    };
    if mode == Some("--report") {
        println!(
            "{}",
            serde_json::to_string_pretty(&summary(&db, view, &plan).await?)?
        );
        return Ok(());
    }
    let worker = worker.as_mut().unwrap();
    let mut events = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(progress.join("events.jsonl"))?;
    let pilot = mode == Some("--pilot");
    let mut groups = BTreeMap::<&str, Vec<&Candidate>>::new();
    for c in &plan.candidates {
        groups.entry(&c.format).or_default().push(c);
    }
    let chosen: Vec<_> = if pilot {
        groups
            .values()
            .flat_map(|group| {
                let n = group.len();
                let positions = [0, n / 2, n - 1]
                    .into_iter()
                    .collect::<std::collections::BTreeSet<_>>();
                positions.into_iter().map(|i| group[i])
            })
            .collect()
    } else {
        let checked: Pilot = serde_json::from_reader(
            fs::File::open(progress.join("pilot.json"))
                .context("Run the pilot and verify its outputs before starting the batch")?,
        )?;
        ["gltf", "obj", "fbx", "blend"]
            .into_iter()
            .filter(|format| checked.formats.contains(*format))
            .flat_map(|format| groups.get(format).into_iter().flatten().copied())
            .collect()
    };
    let snapshot = progress.join("progress.json");
    write_json(
        &snapshot,
        &json!({"phase":if pilot {"pilot"} else {"batch"},"status":"running","time":now(),"pid":std::process::id(),"counts":summary(&db,view,&plan).await?}),
    )?;
    let result = async {
        let mut streaks = HashMap::<&str, usize>::new();
        let mut pilot_ready = std::collections::BTreeSet::new();
        let mut paused_formats = HashSet::new();
        let mut touched = 0;
        for c in &chosen {
            if paused_formats.contains(c.format.as_str()) { continue; }
            let state = current_state(&db,c.id).await?;
            if c.preexisting || state.as_deref().is_some_and(|s| matches!(s, "ready" | "failed")) {
                if state.as_deref() == Some("ready") { pilot_ready.insert(c.format.clone()); }
                continue;
            }
            sqlx::query(sqlx::AssertSqlSafe(format!("INSERT OR IGNORE INTO model_glb_derivatives(asset_id) SELECT id FROM {} WHERE id=? AND kind='model' AND format=? AND coalesce(json_extract(metadata,'$.status'),'')<>'missing'",view.active)))
                .bind(c.id).bind(&c.format).execute(&db).await?;
            let (outcome, reason) = match worker.run_one(&db, view, c.id).await? {
                Outcome::Ready => { streaks.insert(&c.format, 0); pilot_ready.insert(c.format.clone()); ("converted",None) }
                Outcome::Failed(reason) => {
                    let streak = streaks.entry(&c.format).or_default();
                    // A publisher's absolute FBX texture path is a confirmed per-source rejection,
                    // not a converter installation failure. Other repeated failures stop this format.
                    if c.format == "fbx" && reason.starts_with("Absolute or invalid input reference: ") { *streak = 0; }
                    else { *streak += 1; }
                    ("failed", Some(reason))
                }
                Outcome::Skipped => ("skipped",None),
            };
            serde_json::to_writer(&mut events, &json!({"time":now(),"id":c.id,"format":c.format,"name":c.name,"outcome":outcome,"reason":reason}))?;
            writeln!(events)?;
            events.flush()?;
            touched += 1;
            if touched % 25 == 0 || pilot { events.sync_data()?; }
            if touched % 100 == 0 || pilot {
                write_json(&snapshot, &json!({"phase":if pilot {"pilot"} else {"batch"},"status":"running","time":now(),"pid":std::process::id(),"last_id":c.id,"counts":summary(&db,view,&plan).await?}))?;
            }
            if streaks.get(c.format.as_str()).copied().unwrap_or(0) >= 24 {
                eprintln!("GLB {} paused after 24 consecutive unexpected conversion failures", c.format);
                paused_formats.insert(c.format.as_str());
            }
        }
        if pilot {
            let blocked_formats: Vec<_> = groups.keys().filter(|format| !pilot_ready.contains(**format)).map(|&f| f.to_owned()).collect();
            write_json(&progress.join("pilot.json"), &Pilot { time: now(), ids: chosen.iter().map(|c| c.id).collect(), formats: pilot_ready, blocked_formats: blocked_formats.clone() })?;
            ensure!(blocked_formats.is_empty(), "Pilot produced no valid GLB for: {}. Other formats can continue after independent verification.", blocked_formats.join(", "));
        }
        ensure!(paused_formats.is_empty(), "Inspect repeated conversion failures for {paused_formats:?} before resuming");
        Ok::<(), anyhow::Error>(())
    }.await;
    events.sync_all()?;
    let counts = summary(&db, view, &plan).await?;
    let terminal = counts
        .values()
        .all(|v| v.remaining + v.pending + v.running == 0);
    let status = match (&result, pilot, terminal) {
        (Err(_), _, _) => "paused",
        (Ok(()), true, _) => "pilot_finished",
        (Ok(()), false, true) => "finished",
        _ => "incomplete",
    };
    let report = json!({"phase":if pilot {"pilot"} else {"batch"},"status":status,"time":now(),"error":result.as_ref().err().map(|e|format!("{e:#}")),"counts":counts});
    write_json(&snapshot, &report)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    result?;
    ensure!(
        pilot || terminal,
        "History has unresolved inputs; rerun to resume"
    );
    Ok(())
}

async fn current_state(db: &SqlitePool, id: i64) -> Result<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT state FROM model_glb_derivatives WHERE asset_id=?")
            .bind(id)
            .fetch_optional(db)
            .await?,
    )
}

async fn summary(db: &SqlitePool, view: Catalog, plan: &Plan) -> Result<BTreeMap<String, Counts>> {
    let rows: HashMap<i64, (String, Option<String>)> = sqlx::query_as::<_, (i64,String,Option<String>)>(sqlx::AssertSqlSafe(format!(
        "SELECT a.id,a.format,d.state FROM {} a LEFT JOIN model_glb_derivatives d ON d.asset_id=a.id WHERE a.kind='model' AND a.format IN ('fbx','obj','gltf','blend') AND coalesce(json_extract(a.metadata,'$.status'),'')<>'missing'",view.active)))
        .fetch_all(db).await?.into_iter().map(|(id,format,state)|(id,(format,state))).collect();
    let mut result = BTreeMap::<String, Counts>::new();
    for c in &plan.candidates {
        let count = result.entry(c.format.clone()).or_default();
        count.total += 1;
        match rows.get(&c.id).filter(|(format, _)| format == &c.format) {
            _ if c.preexisting => count.skipped += 1,
            None => count.skipped += 1,
            Some((_, state)) => match state.as_deref() {
                Some("ready") => count.converted += 1,
                Some("failed") => count.failed += 1,
                Some("running") => count.running += 1,
                Some("pending") => count.pending += 1,
                _ => count.remaining += 1,
            },
        }
    }
    Ok(result)
}
