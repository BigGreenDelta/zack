//! Customers from another program: a run that is looked at first, and can be taken back as a whole.
use super::*;
use std::collections::BTreeMap;

words! {
    pub enum ImportSource {
        Hubspot,
        Csv,
    }
    pub enum ImportState {
        /// The rows come in.
        Reading,
        /// Everything is there and nothing is written yet.
        Ready,
        Writing,
        Done,
        Stopped,
        Failed,
        Undoing,
        Undone,
    }
    pub enum ImportStep {
        /// Only tells how it stands.
        Look,
        /// Starts writing, or goes on after a stop.
        Write,
        Stop,
        Undo,
    }
    pub enum ImportKind {
        Contact,
        Company,
        Deal,
        Note,
        Task,
        Pipeline,
        Field,
    }
}
record! {
    /// Exactly one of these. None of them tells the runs so far.
    pub struct CrmImportInput {
        pub start: Option<ImportStart>,
        pub rows: Option<ImportRows>,
        pub run: Option<ImportRunStep>,
    }
    pub struct ImportStart {
        pub id: Id,
        pub source: ImportSource,
        /// Where the key of the other program lies in Zack.
        pub key: Option<KeyRef>,
        /// Mails too. They need a right of their own there.
        pub mails: Option<bool>,
        /// The time zone of the files, like Europe/Berlin.
        pub zone: Option<String>,
        /// Only for those who start it, until somebody shares it.
        pub scope: Option<Scope>,
    }
    /// Lines of a file.
    pub struct ImportRows {
        pub id: Id,
        pub of: ImportKind,
        #[schemars(length(max = 200))]
        pub columns: Vec<String>,
        /// Which column goes where: a field as in the record, own ones as `fields.key`, `-` for nowhere.
        /// What is left out Zack guesses, and says so.
        pub into: Option<BTreeMap<String, String>>,
        #[schemars(length(max = 500))]
        pub rows: Vec<Vec<String>>,
        /// Where these lines begin, from 0. Sent again they change nothing.
        pub first: u32,
        pub last: bool,
    }
    pub struct ImportRunStep {
        pub id: Id,
        pub step: ImportStep,
        /// Who the people of the other program are here. Null for nobody.
        pub people: Option<BTreeMap<String, Option<Id>>>,
        pub into: Option<Vec<ImportColumn>>,
    }
    pub struct ImportColumn {
        pub of: ImportKind,
        /// Its name in the file or in the other program.
        pub column: String,
        /// `-` for nowhere.
        pub field: String,
        /// Some of what is in it.
        pub samples: Option<Vec<String>>,
        pub guessed: Option<bool>,
    }
    pub struct ImportRun {
        pub id: Id,
        pub source: ImportSource,
        pub state: ImportState,
        /// The account of the other program, or the name of the file.
        pub account: Option<String>,
        pub by: Id,
        pub at: Time,
        pub ended: Option<Time>,
        pub counts: Vec<ImportCount>,
        pub people: Vec<ImportPerson>,
        pub columns: Vec<ImportColumn>,
        /// At most a hundred. `problems_count` has them all.
        pub problems: Vec<ImportProblem>,
        pub problems_count: u32,
        /// What a person has to do before it goes on.
        pub waits: Option<String>,
    }
    pub struct ImportCount {
        pub of: ImportKind,
        /// How many there are, and how many are through.
        pub all: u32,
        pub done: u32,
        pub new: u32,
        pub changed: u32,
        pub same: u32,
        pub left_out: u32,
    }
    pub struct ImportPerson {
        pub outside: String,
        pub name: String,
        pub email: Option<String>,
        pub is: Option<Id>,
        /// How many records are theirs.
        pub records: u32,
    }
    pub struct ImportProblem {
        pub of: ImportKind,
        pub outside: Option<String>,
        pub name: Option<String>,
        pub says: String,
    }
    /// Newest first.
    pub struct CrmImportOutput {
        pub runs: Vec<ImportRun>,
    }
}
impl CrmImportInput {
    pub(crate) fn valid(&self) -> bool {
        let given = [
            self.start.is_some(),
            self.rows.is_some(),
            self.run.is_some(),
        ];
        given.iter().filter(|g| **g).count() <= 1
            && self
                .start
                .as_ref()
                .is_none_or(|s| s.key.is_some() == (s.source == ImportSource::Hubspot))
            && self.rows.as_ref().is_none_or(|r| {
                let width = r.columns.len();
                (1..=200).contains(&width)
                    && r.rows.len() <= 500
                    && r.rows.iter().all(|line| line.len() <= width)
            })
    }
}
