//! One-time changes to stored data that need Rust, such as reading addresses out of headers,
//! so they cannot be SQL migrations. They run right after the migrations.
//!
//! SQLite's `user_version` counts the steps a database has had. Never reorder or remove a
//! step; add new ones at the end.

use diesel::prelude::*;
use diesel::sql_types::BigInt;

use crate::error::DbError;
use crate::repo::recount_contacts;

type Step = fn(&mut SqliteConnection) -> Result<(), DbError>;

const STEPS: [Step; 1] = [
    // Mail stored before the contacts table existed was never counted.
    recount_contacts,
];

pub(crate) fn run(conn: &mut SqliteConnection) -> Result<(), DbError> {
    conn.immediate_transaction(|conn| {
        let done = usize::try_from(version(conn)?).unwrap_or(0);
        if done >= STEPS.len() {
            return Ok(());
        }
        for step in &STEPS[done..] {
            step(conn)?;
        }
        // PRAGMA takes no bound values.
        diesel::sql_query(format!("PRAGMA user_version = {}", STEPS.len())).execute(conn)?;
        tracing::info!(from = done, to = STEPS.len(), "updated stored data");
        Ok(())
    })
}

fn version(conn: &mut SqliteConnection) -> Result<i64, DbError> {
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = BigInt)]
        user_version: i64,
    }
    Ok(diesel::sql_query("PRAGMA user_version")
        .get_result::<Row>(conn)?
        .user_version)
}

#[cfg(test)]
mod tests {
    use diesel::connection::SimpleConnection;

    use super::*;
    use crate::Database;
    use crate::test_util::{query_int, query_text};

    const CONTACTS: &str = "SELECT group_concat(line, '; ') AS v FROM (
        SELECT printf('%s <%s> %d/%d', coalesce(name, '-'), email, use_count, sent_count) AS line
        FROM contacts ORDER BY email_key)";

    #[test]
    fn mail_stored_before_contacts_existed_is_counted_once() {
        let db = Database::open_in_memory().unwrap();
        let mut conn = db.pool.get().unwrap();
        conn.batch_execute(
            "INSERT INTO accounts (id, provider, email, scopes, created_at, updated_at)
                 VALUES (1, 'gmail', 'me@example.com', '', 0, 0);
             INSERT INTO labels (id, account_id, remote_id, name, kind) VALUES
                 (1, 1, 'INBOX', 'Inbox', 'system'), (2, 1, 'SENT', 'Sent', 'system'),
                 (3, 1, 'DRAFT', 'Draft', 'system');
             INSERT INTO threads (id, account_id, remote_id, subject, snippet, last_message_at)
                 VALUES (1, 1, 't1', '', '', 0);
             INSERT INTO messages (id, account_id, thread_id, remote_id, from_addr, to_addrs,
                                   cc_addrs, subject, date, snippet, size) VALUES
                 (1, 1, 1, 'm1', 'Bo <bo@example.com>', 'me@example.com', NULL, '', 1, '', 1),
                 (2, 1, 1, 'm2', 'me@example.com', '\"Ruiz, Ana\" <ana@example.com>, bo@example.com',
                  'cy@example.com', '', 2, '', 1),
                 (3, 1, 1, 'm3', 'me@example.com', 'dee@example.com', NULL, '', 3, '', 1);
             INSERT INTO message_labels (message_id, label_id) VALUES (1, 1), (2, 1), (2, 2), (3, 3);
             -- Counted by a sync since, so starting over must not count it twice.
             INSERT INTO contacts (account_id, email_key, email, use_count, last_used_at)
                 VALUES (1, 'bo@example.com', 'bo@example.com', 1, 1);
             PRAGMA user_version = 0;",
        )
        .unwrap();

        run(&mut conn).unwrap();
        let expected = "Ruiz, Ana <ana@example.com> 1/1; Bo <bo@example.com> 2/1; \
                        - <cy@example.com> 1/1";
        assert_eq!(query_text(&mut conn, CONTACTS), expected);

        conn.batch_execute("DELETE FROM contacts WHERE email_key = 'cy@example.com'")
            .unwrap();
        run(&mut conn).unwrap();
        assert_eq!(
            query_int(&mut conn, "SELECT count(*) AS v FROM contacts"),
            2
        );
    }
}
