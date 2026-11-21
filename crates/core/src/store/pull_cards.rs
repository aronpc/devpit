//! Pull requests claimed as cards, once each per project.
//!
//! A routine watching pull requests claims one for a project and the card it
//! made is the answer: from then on the same pull request is that card, not a
//! second one beside it. The key is host, repository, number and project — a
//! pull request two projects share is a card in each, and no smaller key
//! says so.

use rusqlite::OptionalExtension;

use crate::store::board::now;
use crate::store::{Store, StoreError};

/// A pull request as it is claimed: where it lives, which one it is, and
/// where to find it again.
pub struct PullRequest<'a> {
    pub host: &'a str,
    /// `owner/name`, normalized before it gets here.
    pub repository: &'a str,
    pub number: i64,
    pub url: &'a str,
}

/// What a claim came to.
pub struct PullClaim {
    pub card_id: String,
    /// `false` when the pull request was claimed already: the card is the
    /// first claim's, and this call made nothing.
    pub made: bool,
}

impl Store {
    /// Claims a pull request for a project, making its card at the end of a
    /// lane. The claim and the card are one transaction, and the claim's key
    /// is what refuses the second claim of the same pull request: the index
    /// lands the row or it does not, whatever raced to get here.
    pub fn claim_pull_request(
        &self,
        project_id: &str,
        column_id: &str,
        title: &str,
        pr: &PullRequest<'_>,
    ) -> Result<PullClaim, StoreError> {
        let tx = self.writing()?;
        let id = format!("card_{}", ulid::Ulid::generate());
        let position: i64 = tx.query_row(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM card WHERE column_id = ?1",
            [column_id],
            |row| row.get(0),
        )?;
        let at = now();
        tx.execute(
            super::card_numbers::INSERT,
            rusqlite::params![id, project_id, column_id, title, "", position, at],
        )?;
        let claim = tx.execute(
            "INSERT INTO pull_request_claim \
             (host, repository, number, project_id, card_id, url, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                pr.host,
                pr.repository,
                pr.number,
                project_id,
                id,
                pr.url,
                at
            ],
        );
        let card_id = match claim {
            Ok(_) => id,
            // Claimed already: the card that holds it is the answer. The
            // transaction drops without committing, so the card this call
            // had made on the way in is not left beside it.
            Err(rusqlite::Error::SqliteFailure(failure, _))
                if failure.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY =>
            {
                return Ok(PullClaim {
                    card_id: tx.query_row(
                        "SELECT card_id FROM pull_request_claim \
                         WHERE host = ?1 AND repository = ?2 AND number = ?3 AND project_id = ?4",
                        rusqlite::params![pr.host, pr.repository, pr.number, project_id],
                        |row| row.get(0),
                    )?,
                    made: false,
                });
            }
            Err(err) => return Err(err.into()),
        };
        tx.commit()?;
        Ok(PullClaim {
            card_id,
            made: true,
        })
    }

    /// The claim on a pull request in a project, if it holds one: its card
    /// and the pull request's URL, as they were claimed.
    pub fn pull_request_claim(
        &self,
        host: &str,
        repository: &str,
        number: i64,
        project_id: &str,
    ) -> Result<Option<(String, String)>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT card_id, url FROM pull_request_claim \
                 WHERE host = ?1 AND repository = ?2 AND number = ?3 AND project_id = ?4",
                rusqlite::params![host, repository, number, project_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }
}

#[cfg(test)]
#[path = "pull_cards_tests.rs"]
mod tests;
