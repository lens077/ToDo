//! On-device article collections. Relationship writes are deltas, not last-writer-wins snapshots.
use super::*;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReadingShelf {
    pub id: String,
    pub label: String,
    pub articles: Vec<String>,
}
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ShelfChange {
    Load,
    Import {
        legacy: Vec<ReadingShelf>,
    },
    Create {
        id: String,
        label: String,
        article: Option<String>,
    },
    Assign {
        id: String,
        article: String,
        selected: bool,
    },
}
impl ReadingStore {
    pub fn change_shelves(&self, change: ShelfChange) -> Result<Vec<ReadingShelf>> {
        let mut connection = self.connect()?;
        let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        match change {
            ShelfChange::Load => {}
            ShelfChange::Import { legacy } => {
                if tx.execute(
                    "INSERT OR IGNORE INTO reading_library_meta(key) VALUES ('webview-shelves-v1')",
                    [],
                )? > 0
                {
                    for shelf in legacy {
                        tx.execute(
                            "INSERT INTO reading_shelves(id,label) VALUES (?1,?2)",
                            params![shelf.id, shelf.label.trim()],
                        )?;
                        for article in shelf.articles {
                            // Older WebViews could retain deleted articles; never recreate them.
                            tx.execute("INSERT OR IGNORE INTO reading_shelf_members(shelf_id,article_id) SELECT ?1,id FROM articles WHERE id=?2",params![shelf.id,article])?;
                        }
                    }
                }
            }
            ShelfChange::Create { id, label, article } => {
                tx.execute(
                    "INSERT INTO reading_shelves(id,label) VALUES (?1,?2)",
                    params![id, label.trim()],
                )?;
                if let Some(article) = article {
                    tx.execute(
                        "INSERT INTO reading_shelf_members(shelf_id,article_id) VALUES (?1,?2)",
                        params![id, article],
                    )?;
                }
            }
            ShelfChange::Assign {
                id,
                article,
                selected,
            } => {
                if selected {
                    tx.execute("INSERT OR IGNORE INTO reading_shelf_members(shelf_id,article_id) VALUES (?1,?2)",params![id,article])?;
                } else {
                    tx.execute(
                        "DELETE FROM reading_shelf_members WHERE shelf_id=?1 AND article_id=?2",
                        params![id, article],
                    )?;
                }
            }
        }
        let mut shelves: Vec<ReadingShelf> = Vec::new();
        {
            let mut q=tx.prepare("SELECT s.id,s.label,m.article_id FROM reading_shelves s LEFT JOIN reading_shelf_members m ON m.shelf_id=s.id ORDER BY s.rowid,m.article_id")?;
            let mut rows = q.query([])?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                if shelves.last().is_none_or(|s| s.id != id) {
                    shelves.push(ReadingShelf {
                        id,
                        label: row.get(1)?,
                        articles: vec![],
                    });
                }
                if let Some(article) = row.get::<_, Option<String>>(2)? {
                    shelves
                        .last_mut()
                        .expect("inserted above")
                        .articles
                        .push(article);
                }
            }
        }
        tx.commit()?;
        Ok(shelves)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejected_legacy_import_rolls_back_marker_and_closed_database_copy_recovers_collections() {
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        let good = ReadingShelf {
            id: "one".into(),
            label: "工程".into(),
            articles: vec![],
        };
        let bad = ReadingShelf {
            id: "bad".into(),
            label: "".into(),
            articles: vec![],
        };
        assert!(store
            .change_shelves(ShelfChange::Import {
                legacy: vec![good.clone(), bad]
            })
            .is_err());
        assert!(store.change_shelves(ShelfChange::Load).unwrap().is_empty());
        assert_eq!(
            store
                .change_shelves(ShelfChange::Import {
                    legacy: vec![good.clone()]
                })
                .unwrap(),
            vec![good.clone()]
        );
        drop(store);
        let restore = tempfile::tempdir().unwrap();
        std::fs::copy(
            dir.path().join("reading.sqlite"),
            restore.path().join("reading.sqlite"),
        )
        .unwrap();
        assert_eq!(
            ReadingStore::new(restore.path())
                .change_shelves(ShelfChange::Load)
                .unwrap(),
            vec![good]
        );
    }
    #[test]
    fn shelves_survive_restart_one_time_import_and_article_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        let article = store
            .add_pending("https://example.test/one")
            .unwrap()
            .article
            .id;
        let old = ReadingShelf {
            id: "stable".into(),
            label: "工程".into(),
            articles: vec![article.clone(), "deleted".into()],
        };
        let imported = store
            .change_shelves(ShelfChange::Import {
                legacy: vec![old.clone()],
            })
            .unwrap();
        assert_eq!(imported[0].articles, vec![article.clone()]);
        drop(store);
        let reopened = ReadingStore::new(dir.path());
        let assigned = reopened
            .change_shelves(ShelfChange::Create {
                id: "new".into(),
                label: "新建".into(),
                article: Some(article.clone()),
            })
            .unwrap();
        assert_eq!(assigned.len(), 2);
        reopened
            .change_shelves(ShelfChange::Assign {
                id: "stable".into(),
                article: article.clone(),
                selected: false,
            })
            .unwrap();
        let rows = reopened
            .change_shelves(ShelfChange::Import { legacy: vec![old] })
            .unwrap();
        assert!(rows[0].articles.is_empty());
        assert_eq!(rows[1].articles, vec![article.clone()]);
        assert!(reopened
            .change_shelves(ShelfChange::Create {
                id: "invalid".into(),
                label: "无效".into(),
                article: Some("missing".into())
            })
            .is_err());
        reopened.remove(&article).unwrap();
        let rows = reopened.change_shelves(ShelfChange::Load).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|s| s.articles.is_empty()));
    }
}
