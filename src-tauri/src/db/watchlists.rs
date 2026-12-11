//! Named watchlists in SQLite (charts spec section 4.6).
//!
//! Pure SQL over a `&Connection` (a `&Transaction` derefs to one), used inside
//! `Db::write` and `Db::read`. Positions are always rewritten as `0..n-1` after
//! an insert, delete or reorder. Resolution against the master contract
//! happens outside, with [`to_view`].

use std::collections::HashSet;

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::{AppError, AppResult};
use crate::symbols::InstrumentIndex;
use crate::types::{InstrumentRef, WatchlistItemView, WatchlistSummary, WatchlistView};

/// Most watchlists kept.
pub const MAX_WATCHLISTS: usize = 20;
/// Most instruments in one watchlist.
pub const MAX_WATCHLIST_ITEMS: usize = 200;
/// Longest watchlist name, in characters.
pub const MAX_NAME_CHARS: usize = 40;
/// Setting that marks the CRUDEOIL seed as still to do (value `pending`).
pub const SEED_SETTING: &str = "watchlist_seed_crudeoil";

/// One stored item, not yet resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredItem {
    pub id: i64,
    pub symbol: String,
    pub exchange: String,
    pub position: i64,
}

/// One stored list with its items in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredWatchlist {
    pub id: i64,
    pub name: String,
    pub position: i64,
    pub items: Vec<StoredItem>,
}

fn list_gone() -> AppError {
    AppError::not_found("This watchlist no longer exists.")
}

/// Trims and checks a name: 1 to 40 characters, no control characters.
pub fn validate_name(name: &str) -> AppResult<String> {
    let n = name.trim();
    let len = n.chars().count();
    if len == 0 || len > MAX_NAME_CHARS || n.chars().any(char::is_control) {
        return Err(AppError::validation("Give the watchlist a name of 1 to 40 characters."));
    }
    Ok(n.to_string())
}

/// Every list, ordered by position.
pub fn list(conn: &Connection) -> AppResult<Vec<WatchlistSummary>> {
    let mut stmt = conn.prepare(
        "SELECT w.id, w.name, w.position, (SELECT COUNT(*) FROM watchlist_items i WHERE i.watchlist_id = w.id)
         FROM watchlists w ORDER BY w.position, w.id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(WatchlistSummary { id: r.get(0)?, name: r.get(1)?, position: r.get(2)?, item_count: r.get(3)? })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// One list summary, `notFound` when it does not exist.
pub fn summary(conn: &Connection, id: i64) -> AppResult<WatchlistSummary> {
    conn.query_row(
        "SELECT w.id, w.name, w.position, (SELECT COUNT(*) FROM watchlist_items i WHERE i.watchlist_id = w.id)
         FROM watchlists w WHERE w.id = ?1",
        [id],
        |r| Ok(WatchlistSummary { id: r.get(0)?, name: r.get(1)?, position: r.get(2)?, item_count: r.get(3)? }),
    )
    .optional()?
    .ok_or_else(list_gone)
}

/// One list with its items in order, `notFound` when it does not exist.
pub fn load(conn: &Connection, id: i64) -> AppResult<StoredWatchlist> {
    let s = summary(conn, id)?;
    let mut stmt = conn.prepare(
        "SELECT id, symbol, exchange, position FROM watchlist_items WHERE watchlist_id = ?1 ORDER BY position, id",
    )?;
    let items = stmt
        .query_map([id], |r| Ok(StoredItem { id: r.get(0)?, symbol: r.get(1)?, exchange: r.get(2)?, position: r.get(3)? }))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(StoredWatchlist { id: s.id, name: s.name, position: s.position, items })
}

/// Resolves each item against the current index (`resolved: false` when the
/// instrument is not in it: expired, or the index is not loaded).
pub fn to_view(list: StoredWatchlist, index: &InstrumentIndex) -> WatchlistView {
    WatchlistView {
        id: list.id,
        name: list.name,
        position: list.position,
        items: list
            .items
            .into_iter()
            .map(|i| {
                let instrument = index.get(&i.exchange, &i.symbol).map(|r| r.to_symbol_row());
                WatchlistItemView {
                    id: i.id,
                    symbol: i.symbol,
                    exchange: i.exchange,
                    position: i.position,
                    resolved: instrument.is_some(),
                    instrument,
                }
            })
            .collect(),
    }
}

fn name_taken(conn: &Connection, name: &str, except_id: Option<i64>) -> AppResult<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM watchlists WHERE name = ?1 COLLATE NOCASE AND id IS NOT ?2)",
        params![name, except_id],
        |r| r.get(0),
    )?)
}

fn renumber_lists(conn: &Connection) -> AppResult<()> {
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM watchlists ORDER BY position, id")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    write_list_order(conn, &ids)
}

fn write_list_order(conn: &Connection, ids: &[i64]) -> AppResult<()> {
    let mut stmt = conn.prepare("UPDATE watchlists SET position = ?1 WHERE id = ?2")?;
    for (pos, id) in ids.iter().enumerate() {
        stmt.execute(params![pos as i64, id])?;
    }
    Ok(())
}

fn item_ids(conn: &Connection, list_id: i64) -> AppResult<Vec<i64>> {
    Ok(conn
        .prepare("SELECT id FROM watchlist_items WHERE watchlist_id = ?1 ORDER BY position, id")?
        .query_map([list_id], |r| r.get(0))?
        .collect::<Result<_, _>>()?)
}

fn write_item_order(conn: &Connection, ids: &[i64]) -> AppResult<()> {
    let mut stmt = conn.prepare("UPDATE watchlist_items SET position = ?1 WHERE id = ?2")?;
    for (pos, id) in ids.iter().enumerate() {
        stmt.execute(params![pos as i64, id])?;
    }
    Ok(())
}

fn touch(conn: &Connection, list_id: i64, now_ms: i64) -> AppResult<()> {
    conn.execute("UPDATE watchlists SET updated_at_ms = ?1 WHERE id = ?2", params![now_ms, list_id])?;
    Ok(())
}

fn is_permutation(given: &[i64], existing: &[i64]) -> bool {
    if given.len() != existing.len() {
        return false;
    }
    let a: HashSet<i64> = given.iter().copied().collect();
    let b: HashSet<i64> = existing.iter().copied().collect();
    a.len() == given.len() && a == b
}

/// Creates a list, appended last.
pub fn create(conn: &Connection, name: &str, now_ms: i64) -> AppResult<WatchlistSummary> {
    let name = validate_name(name)?;
    if name_taken(conn, &name, None)? {
        return Err(AppError::validation("A watchlist with this name exists already."));
    }
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM watchlists", [], |r| r.get(0))?;
    if count as usize >= MAX_WATCHLISTS {
        return Err(AppError::validation("At most 20 watchlists can be kept."));
    }
    conn.execute(
        "INSERT INTO watchlists (name, position, created_at_ms, updated_at_ms) VALUES (?1, ?2, ?3, ?3)",
        params![name, count, now_ms],
    )?;
    let id = conn.last_insert_rowid();
    renumber_lists(conn)?;
    summary(conn, id)
}

/// Renames a list (unique ignoring case; the same name in another case is fine for the list itself).
pub fn rename(conn: &Connection, id: i64, name: &str, now_ms: i64) -> AppResult<WatchlistSummary> {
    let name = validate_name(name)?;
    summary(conn, id)?;
    if name_taken(conn, &name, Some(id))? {
        return Err(AppError::validation("A watchlist with this name exists already."));
    }
    conn.execute("UPDATE watchlists SET name = ?1, updated_at_ms = ?2 WHERE id = ?3", params![name, now_ms, id])?;
    summary(conn, id)
}

/// Deletes a list and its items. The last list cannot be deleted.
pub fn delete(conn: &Connection, id: i64) -> AppResult<Vec<WatchlistSummary>> {
    summary(conn, id)?;
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM watchlists", [], |r| r.get(0))?;
    if count <= 1 {
        return Err(AppError::validation("The last watchlist cannot be deleted."));
    }
    // Items go by ON DELETE CASCADE; deleted explicitly too, so a connection
    // without foreign keys behaves the same.
    conn.execute("DELETE FROM watchlist_items WHERE watchlist_id = ?1", [id])?;
    conn.execute("DELETE FROM watchlists WHERE id = ?1", [id])?;
    renumber_lists(conn)?;
    list(conn)
}

/// Puts the lists in the order given; `ids` must name every list exactly once.
pub fn reorder_lists(conn: &Connection, ids: &[i64]) -> AppResult<Vec<WatchlistSummary>> {
    let existing: Vec<i64> = list(conn)?.into_iter().map(|s| s.id).collect();
    if !is_permutation(ids, &existing) {
        return Err(AppError::validation("Send every watchlist id exactly once."));
    }
    write_list_order(conn, ids)?;
    list(conn)
}

/// Appends an instrument (already resolved by the caller) to a list.
pub fn add_item(conn: &Connection, list_id: i64, item: &InstrumentRef, now_ms: i64) -> AppResult<StoredWatchlist> {
    let current = load(conn, list_id)?;
    if current.items.iter().any(|i| i.symbol == item.symbol && i.exchange == item.exchange) {
        return Err(AppError::validation("This instrument is already in the watchlist."));
    }
    if current.items.len() >= MAX_WATCHLIST_ITEMS {
        return Err(AppError::validation("A watchlist holds at most 200 instruments."));
    }
    conn.execute(
        "INSERT INTO watchlist_items (watchlist_id, symbol, exchange, position, added_at_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![list_id, item.symbol, item.exchange, current.items.len() as i64, now_ms],
    )?;
    write_item_order(conn, &item_ids(conn, list_id)?)?;
    touch(conn, list_id, now_ms)?;
    load(conn, list_id)
}

/// Removes one item from a list.
pub fn remove_item(conn: &Connection, list_id: i64, item_id: i64, now_ms: i64) -> AppResult<StoredWatchlist> {
    summary(conn, list_id)?;
    let n = conn.execute("DELETE FROM watchlist_items WHERE id = ?1 AND watchlist_id = ?2", params![item_id, list_id])?;
    if n == 0 {
        return Err(AppError::not_found("This instrument is no longer in the watchlist."));
    }
    write_item_order(conn, &item_ids(conn, list_id)?)?;
    touch(conn, list_id, now_ms)?;
    load(conn, list_id)
}

/// Puts the items of a list in the order given; `item_ids` must name every item exactly once.
pub fn reorder_items(conn: &Connection, list_id: i64, ids: &[i64], now_ms: i64) -> AppResult<StoredWatchlist> {
    summary(conn, list_id)?;
    let existing = item_ids(conn, list_id)?;
    if !is_permutation(ids, &existing) {
        return Err(AppError::validation("Send every item id of the watchlist exactly once."));
    }
    write_item_order(conn, ids)?;
    touch(conn, list_id, now_ms)?;
    load(conn, list_id)
}

/// True while the CRUDEOIL seed is still to do.
pub fn seed_pending(conn: &Connection) -> AppResult<bool> {
    Ok(crate::db::settings::get(conn, SEED_SETTING)?.as_deref() == Some("pending"))
}

/// Runs the pending CRUDEOIL seed with `target` (the nearest CRUDEOIL future
/// from the current index): when the first list by position does not hold it
/// yet, shifts its items down by one and inserts it at position 0; then deletes
/// the setting. Does nothing when the seed already ran. Returns true when the
/// setting was cleared.
pub fn apply_seed(conn: &Connection, target: &InstrumentRef, now_ms: i64) -> AppResult<bool> {
    if !seed_pending(conn)? {
        return Ok(false);
    }
    let first: Option<i64> =
        conn.query_row("SELECT id FROM watchlists ORDER BY position, id LIMIT 1", [], |r| r.get(0)).optional()?;
    if let Some(list_id) = first {
        let current = load(conn, list_id)?;
        let present = current.items.iter().any(|i| i.symbol == target.symbol && i.exchange == target.exchange);
        if !present && current.items.len() < MAX_WATCHLIST_ITEMS {
            conn.execute("UPDATE watchlist_items SET position = position + 1 WHERE watchlist_id = ?1", [list_id])?;
            conn.execute(
                "INSERT INTO watchlist_items (watchlist_id, symbol, exchange, position, added_at_ms) VALUES (?1, ?2, ?3, 0, ?4)",
                params![list_id, target.symbol, target.exchange, now_ms],
            )?;
            write_item_order(conn, &item_ids(conn, list_id)?)?;
            touch(conn, list_id, now_ms)?;
        }
    }
    crate::db::settings::delete(conn, SEED_SETTING)?;
    Ok(true)
}

/// Runs the pending CRUDEOIL seed when the index is loaded (charts spec 4.6):
/// the cheap check runs on a read connection, the change in one write
/// transaction. With an empty index nothing happens and it runs again next
/// time; when the index has no current CRUDEOIL future the seed stays pending
/// too. Returns true when the seed ran now.
pub async fn run_pending_seed(
    db: &crate::db::Db,
    index: &InstrumentIndex,
    clock: &dyn crate::clock::Clock,
) -> AppResult<bool> {
    if index.is_empty() || !db.read(seed_pending).await? {
        return Ok(false);
    }
    let Some(rec) = crate::kite::instruments::resolve_dashboard(index, clock.today_ist()) else {
        return Ok(false);
    };
    let target = rec.instrument_ref();
    let now = clock.now_utc_ms();
    db.write(move |tx| apply_seed(tx, &target, now)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::temp_db;
    use crate::error::ErrorKind;

    fn r(sym: &str, ex: &str) -> InstrumentRef {
        InstrumentRef { symbol: sym.into(), exchange: ex.into() }
    }

    fn mem() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        crate::db::migrate(&mut c, 0).unwrap();
        c
    }

    fn symbols(l: &StoredWatchlist) -> Vec<&str> {
        l.items.iter().map(|i| i.symbol.as_str()).collect()
    }

    fn positions_are_dense(l: &StoredWatchlist) -> bool {
        l.items.iter().enumerate().all(|(i, it)| it.position == i as i64)
    }

    #[test]
    fn seed_rows_exist() {
        let c = mem();
        let lists = list(&c).unwrap();
        assert_eq!(lists, vec![WatchlistSummary { id: 1, name: "Default".into(), position: 0, item_count: 2 }]);
        let d = load(&c, 1).unwrap();
        assert_eq!(symbols(&d), vec!["NIFTY", "BANKNIFTY"]);
        assert!(d.items.iter().all(|i| i.exchange == "NSE_INDEX"));
        assert!(positions_are_dense(&d));
        assert!(seed_pending(&c).unwrap());
    }

    #[test]
    fn create_rename_delete() {
        let c = mem();
        let banks = create(&c, "  Banks ", 5).unwrap();
        assert_eq!((banks.name.as_str(), banks.position, banks.item_count), ("Banks", 1, 0));
        let e = create(&c, "BANKS", 5).unwrap_err();
        assert_eq!(e.message, "A watchlist with this name exists already.");
        assert_eq!(create(&c, "   ", 5).unwrap_err().message, "Give the watchlist a name of 1 to 40 characters.");
        assert!(create(&c, &"x".repeat(41), 5).is_err());
        assert!(create(&c, &"x".repeat(40), 5).is_ok());
        assert!(create(&c, "tab\there", 5).is_err());
        // Rename: another list's name in another case is refused, the list's own name in another case is fine.
        assert_eq!(rename(&c, banks.id, "default", 6).unwrap_err().message, "A watchlist with this name exists already.");
        assert_eq!(rename(&c, banks.id, "BANKS", 6).unwrap().name, "BANKS");
        assert_eq!(rename(&c, 999, "X", 6).unwrap_err().kind, ErrorKind::NotFound);
        // Delete with cascade.
        add_item(&c, banks.id, &r("HDFCBANK", "NSE"), 7).unwrap();
        let left = delete(&c, banks.id).unwrap();
        assert_eq!(left.len(), 2);
        assert!(left.iter().enumerate().all(|(i, s)| s.position == i as i64));
        let orphans: i64 =
            c.query_row("SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id = ?1", [banks.id], |r| r.get(0)).unwrap();
        assert_eq!(orphans, 0);
        assert_eq!(delete(&c, banks.id).unwrap_err().kind, ErrorKind::NotFound);
        // The last list cannot be deleted.
        let other = left.iter().find(|s| s.id != 1).unwrap().id;
        delete(&c, other).unwrap();
        assert_eq!(delete(&c, 1).unwrap_err().message, "The last watchlist cannot be deleted.");
    }

    #[test]
    fn list_and_item_limits() {
        let c = mem();
        for n in 1..MAX_WATCHLISTS {
            create(&c, &format!("L{n}"), 1).unwrap();
        }
        assert_eq!(list(&c).unwrap().len(), MAX_WATCHLISTS);
        assert_eq!(create(&c, "One more", 1).unwrap_err().message, "At most 20 watchlists can be kept.");

        let id = list(&c).unwrap()[1].id;
        for n in 0..MAX_WATCHLIST_ITEMS {
            add_item(&c, id, &r(&format!("S{n}"), "NSE"), 1).unwrap();
        }
        let e = add_item(&c, id, &r("EXTRA", "NSE"), 1).unwrap_err();
        assert_eq!(e.message, "A watchlist holds at most 200 instruments.");
        // A duplicate is reported as such even on a full list.
        assert_eq!(add_item(&c, id, &r("S0", "NSE"), 1).unwrap_err().message, "This instrument is already in the watchlist.");
        assert_eq!(add_item(&c, 999, &r("S0", "NSE"), 1).unwrap_err().message, "This watchlist no longer exists.");
    }

    #[test]
    fn remove_and_reorder_rewrite_positions() {
        let c = mem();
        let l = add_item(&c, 1, &r("RELIANCE", "NSE"), 2).unwrap();
        assert_eq!(symbols(&l), vec!["NIFTY", "BANKNIFTY", "RELIANCE"]);
        assert_eq!(add_item(&c, 1, &r("RELIANCE", "NSE"), 2).unwrap_err().message, "This instrument is already in the watchlist.");
        // The same symbol on another exchange is another instrument.
        let l = add_item(&c, 1, &r("RELIANCE", "BSE"), 2).unwrap();
        assert_eq!(l.items.len(), 4);
        let ids: Vec<i64> = l.items.iter().map(|i| i.id).collect();
        let l = remove_item(&c, 1, ids[1], 3).unwrap();
        assert_eq!(symbols(&l), vec!["NIFTY", "RELIANCE", "RELIANCE"]);
        assert!(positions_are_dense(&l));
        assert_eq!(remove_item(&c, 1, ids[1], 3).unwrap_err().kind, ErrorKind::NotFound);
        let new_order = vec![ids[3], ids[0], ids[2]];
        let l = reorder_items(&c, 1, &new_order, 4).unwrap();
        assert_eq!(l.items.iter().map(|i| i.id).collect::<Vec<_>>(), new_order);
        assert!(positions_are_dense(&l));
        let msg = "Send every item id of the watchlist exactly once.";
        assert_eq!(reorder_items(&c, 1, &[ids[3], ids[0]], 4).unwrap_err().message, msg);
        assert_eq!(reorder_items(&c, 1, &[ids[3], ids[0], ids[0]], 4).unwrap_err().message, msg);
        assert_eq!(reorder_items(&c, 1, &[ids[3], ids[0], ids[1]], 4).unwrap_err().message, msg);
        // Lists.
        let b = create(&c, "B", 5).unwrap();
        let a = create(&c, "A", 5).unwrap();
        let lists = reorder_lists(&c, &[a.id, 1, b.id]).unwrap();
        assert_eq!(lists.iter().map(|s| (s.id, s.position)).collect::<Vec<_>>(), vec![(a.id, 0), (1, 1), (b.id, 2)]);
        let msg = "Send every watchlist id exactly once.";
        assert_eq!(reorder_lists(&c, &[a.id, 1]).unwrap_err().message, msg);
        assert_eq!(reorder_lists(&c, &[a.id, 1, 1]).unwrap_err().message, msg);
        assert_eq!(reorder_lists(&c, &[a.id, 1, 77]).unwrap_err().message, msg);
    }

    fn fixture_index() -> InstrumentIndex {
        use crate::kite::instruments::{load_index_map, parse_dump};
        use crate::symbols::transform::transform_rows;
        let c = mem();
        let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/instruments_sample.csv")).unwrap();
        let parsed = parse_dump(&bytes).unwrap();
        let out = transform_rows(&parsed.rows, &load_index_map(&c).unwrap(), parsed.malformed);
        InstrumentIndex::build(out.records, 1)
    }

    #[test]
    fn crudeoil_seed_runs_once_at_the_top_of_the_first_list() {
        let c = mem();
        let index = fixture_index();
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let rec = crate::kite::instruments::resolve_dashboard(&index, today).unwrap();
        let target = rec.instrument_ref();
        assert_eq!(target, r("CRUDEOIL18DEC26FUT", "MCX"));
        assert!(apply_seed(&c, &target, 9).unwrap());
        let d = load(&c, 1).unwrap();
        assert_eq!(symbols(&d), vec!["CRUDEOIL18DEC26FUT", "NIFTY", "BANKNIFTY"]);
        assert!(positions_are_dense(&d));
        assert!(!seed_pending(&c).unwrap());
        // Once only.
        assert!(!apply_seed(&c, &target, 10).unwrap());
        assert_eq!(load(&c, 1).unwrap().items.len(), 3);
        // The view resolves CRUDEOIL against the fixture (the index symbols are not in this fixture).
        let v = to_view(load(&c, 1).unwrap(), &index);
        assert!(v.items[0].resolved && v.items[0].instrument.as_ref().is_some_and(|i| i.token == 147523591));
        let v = to_view(load(&c, 1).unwrap(), &InstrumentIndex::empty());
        assert!(v.items.iter().all(|i| !i.resolved && i.instrument.is_none()));
    }

    #[test]
    fn crudeoil_seed_skips_an_existing_row() {
        let c = mem();
        // The user reordered lists and the new first list already holds the future.
        let other = create(&c, "Commodities", 1).unwrap();
        add_item(&c, other.id, &r("CRUDEOIL18DEC26FUT", "MCX"), 1).unwrap();
        reorder_lists(&c, &[other.id, 1]).unwrap();
        assert!(apply_seed(&c, &r("CRUDEOIL18DEC26FUT", "MCX"), 2).unwrap());
        assert_eq!(load(&c, other.id).unwrap().items.len(), 1);
        assert_eq!(load(&c, 1).unwrap().items.len(), 2);
        assert!(!seed_pending(&c).unwrap());
    }

    #[tokio::test]
    async fn pending_seed_waits_for_the_index() {
        let (_dir, db, clock) = temp_db();
        // Empty index: nothing happens and the seed stays pending.
        let ran = run_pending_seed(&db, &InstrumentIndex::empty(), clock.as_ref()).await.unwrap();
        assert!(!ran);
        assert!(db.read(seed_pending).await.unwrap());
        assert_eq!(db.read(|c| load(c, 1)).await.unwrap().items.len(), 2);
        // With the fixture index it runs once.
        let index = fixture_index();
        assert!(run_pending_seed(&db, &index, clock.as_ref()).await.unwrap());
        assert!(!run_pending_seed(&db, &index, clock.as_ref()).await.unwrap());
        let d = db.read(|c| load(c, 1)).await.unwrap();
        assert_eq!(symbols(&d), vec!["CRUDEOIL18DEC26FUT", "NIFTY", "BANKNIFTY"]);
    }
}
