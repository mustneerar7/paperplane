//! The `messages_fts` index. It is kept by hand: no trigger or cascade updates it.

use diesel::prelude::*;
use diesel::sql_types::BigInt;

/// Indexes a stored message again, reading its row and its body if it has one.
pub(crate) fn index(conn: &mut SqliteConnection, message: i64) -> QueryResult<()> {
    diesel::sql_query(
        "INSERT OR REPLACE INTO messages_fts (rowid, subject, from_addr, snippet, body)
         SELECT m.id, m.subject, m.from_addr, m.snippet, coalesce(b.text, '')
         FROM messages m LEFT JOIN bodies b ON b.message_id = m.id
         WHERE m.id = ?",
    )
    .bind::<BigInt, _>(message)
    .execute(conn)?;
    Ok(())
}

pub(crate) fn remove(conn: &mut SqliteConnection, message: i64) -> QueryResult<()> {
    diesel::sql_query("DELETE FROM messages_fts WHERE rowid = ?")
        .bind::<BigInt, _>(message)
        .execute(conn)?;
    Ok(())
}

/// Call before deleting the account, while its messages still say which rows are its own.
pub(crate) fn remove_account(conn: &mut SqliteConnection, account: i64) -> QueryResult<()> {
    diesel::sql_query(
        "DELETE FROM messages_fts WHERE rowid IN (SELECT id FROM messages WHERE account_id = ?)",
    )
    .bind::<BigInt, _>(account)
    .execute(conn)?;
    Ok(())
}

/// Rewrites the index without what it still holds of deleted messages: deleting a row only
/// marks it, and leaves its words in place.
pub(crate) fn purge_deleted(conn: &mut SqliteConnection) -> QueryResult<()> {
    diesel::sql_query("INSERT INTO messages_fts (messages_fts) VALUES ('optimize')")
        .execute(conn)?;
    Ok(())
}
