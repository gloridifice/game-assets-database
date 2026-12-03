use super::{License, Permission};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Asset {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub description: String,
    pub path: String,
    pub format: String,
    pub size_bytes: i64,
    pub preview_url: Option<String>,
    #[serde(with = "nullable_rating")]
    pub rating: u8,
    pub favorite: bool,
    #[serde(default)]
    pub license: Option<License>,
    #[serde(default)]
    pub inherit_license: bool,
    #[serde(default)]
    pub license_source: Option<String>,
    pub metadata: Value,
    pub tags: Vec<String>,
    pub tag_origins: BTreeMap<String, Vec<String>>,
    pub collections: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AssetPatch {
    pub review_status: Option<String>,
    pub rating_comment: Option<String>,
    pub legacy_license: Option<String>,
    pub license: Option<License>,
    pub inherit_license: bool,
    pub license_source: Option<String>,
    pub source: Option<String>,
    pub name: Option<String>,
    pub kind: Option<String>,
    pub description: Option<String>,
    pub path: Option<String>,
    pub format: Option<String>,
    pub size_bytes: Option<i64>,
    pub preview_url: Option<String>,
    pub rating: Option<u8>,
    pub favorite: Option<bool>,
    pub metadata: Option<Value>,
    pub tags: Option<Vec<String>>,
    pub collections: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchQuery {
    pub q: String,
    pub permission: Option<Permission>,
    pub kinds: Vec<String>,
    pub tags_all: Vec<String>,
    pub tags_any: Vec<String>,
    pub tags_not: Vec<String>,
    pub min_rating: Option<u8>,
    pub max_rating: Option<u8>,
    pub project_id: Option<i64>,
    pub favorite: Option<bool>,
    pub collection: Option<String>,
    pub collection_id: Option<i64>,
    pub root_id: Option<String>,
    pub include_descendants: bool,
    pub sort: String,
    pub page: u32,
    pub page_size: u32,
}

impl Default for SearchQuery {
    fn default() -> Self {
        Self {
            q: String::new(),
            permission: None,
            kinds: vec![],
            tags_all: vec![],
            tags_any: vec![],
            tags_not: vec![],
            min_rating: None,
            max_rating: None,
            project_id: None,
            favorite: None,
            collection: None,
            collection_id: None,
            root_id: None,
            include_descendants: true,
            sort: "updated".into(),
            page: 1,
            page_size: 48,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SearchResult {
    pub items: Vec<Asset>,
    pub total: u64,
    pub page: u32,
    pub page_size: u32,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct BatchEdit {
    pub legacy_license: Option<String>,
    pub license: Option<License>,
    pub ids: Vec<i64>,
    pub add_tags: Vec<String>,
    pub remove_tags: Vec<String>,
    pub add_collections: Vec<String>,
    pub remove_collections: Vec<String>,
    pub rating: Option<u8>,
    pub favorite: Option<bool>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct TagInfo {
    pub name: String,
    pub color: String,
    pub description: String,
    pub aliases: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct TagCount {
    pub name: String,
    pub count: u64,
    pub collection_count: u64,
    pub color: String,
    pub description: String,
    pub aliases: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct CollectionSummary {
    pub license: Option<License>,
    pub id: i64,
    pub name: String,
    pub count: u64,
    pub tags: Vec<String>,
    pub cover_count: u64,
    pub primary_cover_id: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct CoverInfo {
    pub id: i64,
    pub name: String,
    pub mime_type: String,
}

#[derive(Debug, Serialize)]
pub struct CollectionDetail {
    #[serde(flatten)]
    pub summary: CollectionSummary,
    pub covers: Vec<CoverInfo>,
    pub member_types: std::collections::BTreeMap<String, i64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CollectionFilter {
    pub permission: Option<Permission>,
    pub q: String,
    pub tag: String,
}

#[derive(Debug, Serialize)]
pub struct Stats {
    pub total: u64,
    pub favorites: u64,
    pub types: BTreeMap<String, u64>,
}

#[derive(Debug, Serialize)]
pub struct SavedQuery {
    pub id: i64,
    pub name: String,
    pub query: SearchQuery,
}

mod nullable_rating {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(value: &u8, serializer: S) -> Result<S::Ok, S::Error> {
        if *value == 0 {
            serializer.serialize_none()
        } else {
            serializer.serialize_u8(*value)
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
        Ok(Option::<u8>::deserialize(deserializer)?.unwrap_or(0))
    }
}
