use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, types::Json};
use uuid::Uuid;

use crate::{
    error::{Error, Result},
    learning, private_logs,
};

pub type Intervals = BTreeMap<char, u32>;

// Agency for Cultural Affairs, 2010 Jōyō Kanji index, in official table order.
pub const JOYO: &str = include_str!("joyo_kanji.txt");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub collection_id: Uuid,
    pub language: String,
    pub revision: i64,
    pub intervals: Intervals,
}

#[derive(FromRow, Serialize)]
pub struct StoredSnapshot {
    collection_id: Uuid,
    language: String,
    intervals: Json<Intervals>,
}

pub async fn replace(db: &PgPool, user: Uuid, snapshot: Snapshot) -> Result<()> {
    let language = learning::language(&snapshot.language)?;
    if !japanese(&language) {
        return Err(Error::bad(
            "Kanji snapshots require a Japanese language tag",
        ));
    }
    if snapshot.intervals.len() > 25_000
        || snapshot
            .intervals
            .iter()
            .any(|(&kanji, &days)| !is_kanji(kanji) || days > i32::MAX as u32)
    {
        return Err(Error::bad("Invalid kanji maturity snapshot"));
    }
    let mut tx = db.begin().await?;
    private_logs::require_plaintext(&mut tx, user).await?;
    let revision: i64 =
        sqlx::query_scalar("SELECT learning_data_revision FROM accounts WHERE id = $1")
            .bind(user)
            .fetch_one(&mut *tx)
            .await?;
    if revision != snapshot.revision {
        return Err(Error::conflict("Learning data was reset. Sync Anki again."));
    }
    sqlx::query(
        "INSERT INTO anki_kanji_maturity (user_id, collection_id, language, intervals)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (user_id, collection_id, language) DO UPDATE SET intervals = EXCLUDED.intervals",
    )
    .bind(user)
    .bind(snapshot.collection_id)
    .bind(language)
    .bind(Json(snapshot.intervals))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub fn japanese(language: &str) -> bool {
    language.split('-').next() == Some("ja")
}

fn is_kanji(c: char) -> bool {
    matches!(c as u32,
        0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff |
        0x20000..=0x2a6df | 0x2a700..=0x2ee5f | 0x2f800..=0x2fa1f | 0x30000..=0x3347f)
}

pub async fn snapshots(conn: &mut sqlx::PgConnection, user: Uuid) -> Result<Vec<StoredSnapshot>> {
    Ok(sqlx::query_as(
        "SELECT collection_id, language, intervals FROM anki_kanji_maturity
         WHERE user_id = $1 ORDER BY collection_id, language",
    )
    .bind(user)
    .fetch_all(conn)
    .await?)
}

pub async fn maturity(db: &PgPool, user: Uuid) -> Result<Intervals> {
    let mut intervals = Intervals::new();
    let mut conn = db.acquire().await?;
    for snapshot in snapshots(&mut conn, user).await? {
        for (kanji, days) in snapshot.intervals.0 {
            intervals
                .entry(kanji)
                .and_modify(|best| *best = (*best).max(days))
                .or_insert(days);
        }
    }
    Ok(intervals)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_list_is_complete_and_unique() {
        let list: Vec<_> = JOYO.chars().filter(|c| !c.is_whitespace()).collect();
        assert_eq!(list.len(), 2136);
        assert_eq!(
            list.iter().collect::<std::collections::BTreeSet<_>>().len(),
            2136
        );
        assert!(list.iter().copied().all(is_kanji));
        assert!(JOYO.starts_with("亜哀挨愛曖"));
        assert!(JOYO.trim_end().ends_with("脇惑枠湾腕"));
    }
}
