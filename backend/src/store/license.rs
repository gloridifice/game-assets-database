use super::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Commercial,
    Personal,
    None,
    #[default]
    Unknown,
}
impl Permission {
    pub fn key(self) -> &'static str {
        match self {
            Self::Commercial => "commercial",
            Self::Personal => "personal",
            Self::None => "none",
            Self::Unknown => "unknown",
        }
    }
}

pub const PRESETS: &[(&str, Permission)] = &[
    ("CC0-1.0", Permission::Commercial),
    ("CC-BY-4.0", Permission::Commercial),
    ("CC-BY-SA-4.0", Permission::Commercial),
    ("CC-BY-ND-4.0", Permission::Commercial),
    ("CC-BY-NC-4.0", Permission::Personal),
    ("CC-BY-NC-SA-4.0", Permission::Personal),
    ("CC-BY-NC-ND-4.0", Permission::Personal),
    ("MIT", Permission::Commercial),
    ("Apache-2.0", Permission::Commercial),
    ("OFL-1.1", Permission::Commercial),
    ("Proprietary", Permission::Unknown),
    ("Unknown", Permission::Unknown),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct License {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub statement: String,
    #[serde(default)]
    pub permission: Permission,
    #[serde(default)]
    pub purchased: bool,
}
impl License {
    pub fn normalized(&self, imported: bool) -> Result<Self> {
        let mut l = self.clone();
        l.kind = required(&l.kind, "License type")?.to_owned();
        if l.kind.len() > 256 || l.statement.len() > 64 * 1024 {
            return Err(Error::Invalid(
                "License type or statement is too long".into(),
            ));
        }
        if let Some(&(name, permission)) = PRESETS
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&l.kind))
        {
            l.kind = name.into();
            if name != "Proprietary" {
                l.permission = permission;
            }
        }
        if l.kind == "Proprietary" {
            if imported {
                l.purchased = false;
            }
            if l.purchased {
                l.permission = Permission::Commercial;
            } else if l.permission == Permission::Commercial {
                l.permission = Permission::Unknown;
            }
        } else if l.purchased {
            return Err(Error::Invalid(
                "Only Proprietary licenses can record a purchase".into(),
            ));
        }
        Ok(l)
    }
    pub fn encoded(&self, imported: bool) -> Result<String> {
        Ok(json!(self.normalized(imported)?).to_string())
    }
}

pub(super) async fn set_asset_license(
    db: &mut SqliteConnection,
    id: i64,
    license: Option<&License>,
    inherit: bool,
) -> Result<()> {
    if let Some(l) = license {
        if inherit {
            return Err(Error::Invalid(
                "Choose inheritance or an override, not both".into(),
            ));
        }
        sqlx::query("INSERT INTO asset_licenses VALUES(?,?) ON CONFLICT(asset_id) DO UPDATE SET license=excluded.license").bind(id).bind(l.encoded(false)?).execute(db).await?;
    } else if inherit {
        sqlx::query("DELETE FROM asset_licenses WHERE asset_id=?")
            .bind(id)
            .execute(db)
            .await?;
    }
    Ok(())
}

pub fn license_catalog() -> Value {
    json!({"presets":PRESETS.iter().map(|(kind,permission)|json!({"type":kind,"permission":permission})).collect::<Vec<_>>()})
}

impl Store {
    pub async fn set_collection_license(&self, id: i64, l: &License) -> Result<()> {
        sqlx::query("INSERT INTO collection_licenses SELECT id,? FROM active_collections WHERE id=? ON CONFLICT(collection_id) DO UPDATE SET license=excluded.license RETURNING collection_id").bind(l.encoded(false)?).bind(id).fetch_one(&self.pool).await?;
        Ok(())
    }
    pub async fn import_asset_license(&self, ids: &[i64], l: &License) -> Result<()> {
        sqlx::query("INSERT OR IGNORE INTO asset_licenses SELECT value,? FROM json_each(?) WHERE value IN (SELECT id FROM active_assets) AND value NOT IN (SELECT asset_id FROM license_sources)").bind(l.encoded(true)?).bind(json!(ids).to_string()).execute(&self.pool).await?;
        Ok(())
    }
}

pub(super) fn optional_license(row: &SqliteRow) -> Result<Option<License>> {
    let raw: Option<String> = row.try_get("license")?;
    raw.map(|s| {
        serde_json::from_str(&s).map_err(|e| Error::Database(sqlx::Error::Decode(Box::new(e))))
    })
    .transpose()
}
