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
    /// Why something waits, or was not taken as it is there. Windows have words of their own for each.
    pub enum ImportWhy {
        /// The key has to be released to this connection.
        KeyNotReleased,
        /// The key is stored for no host, or for another one.
        KeyHost,
        /// The other program does not know the key, or not any more.
        KeyWrong,
        /// `with` is the right that the key does not have.
        NoRight,
        /// The records come over, and without the right `with` not what belongs to them.
        NoLinks,
        /// Whoever started it is signed out.
        SignedOut,
        /// The other program does not answer. It goes on by itself.
        NoAnswer,
        /// The requests of this day are used up there. It goes on by itself.
        DayOver,
        NoName,
        /// A note or a task about nobody who is here.
        AboutNobody,
        /// Somebody removed it here, so it stays away.
        Removed,
        /// Both sides changed `with`. What is here stays.
        KeptHere,
        /// Several records here fit, so a new one was made.
        SeveralFit,
        /// Its addresses or ids belong to two records here, so it changes neither.
        FitsTwo,
        /// It is there for everybody and the import is private, or the other way round.
        OtherScope,
        /// An earlier line has the id `with` too, and that one is taken.
        Twice,
        /// Another column has something else for `with`, and that one is taken.
        Second,
        /// `with` names what only an admin can make.
        AdminOnly,
        /// `with` is no value of this field.
        BadValue,
        /// The text was longer than fits.
        Cut,
        /// `with` is not among what comes over.
        Missing,
        /// There is no room for `with`: Zack has as many as it can hold.
        TooMany,
        /// Files stay in the other program.
        Files,
        /// Which company belongs to which other one stays there too.
        Parents,
        /// Somebody changed it since, so it stays.
        ChangedSince,
        /// Something else needs it since, so it stays.
        UsedSince,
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
        /// The name of the file.
        pub name: Option<Short<180>>,
        /// The time zone of the files, like Europe/Berlin.
        pub zone: Option<String>,
        /// Only for those who start it, until somebody shares it.
        pub scope: Option<Scope>,
    }
    /// Lines of a file.
    pub struct ImportRows {
        pub id: Id,
        pub of: ImportKind,
        #[schemars(length(max = 1000))]
        pub columns: Vec<String>,
        /// Which column goes where: a field as in the record, own ones as `fields.key`, `-` for nowhere.
        /// What is left out Zack guesses, and says so.
        pub into: Option<BTreeMap<String, String>>,
        /// Sent again they change nothing.
        #[schemars(length(max = 500))]
        pub rows: Vec<Vec<String>>,
        /// Nothing more comes, of any kind. Then Zack looks at everything.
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
        /// What it waits for, or a person has to do before it goes on.
        pub waits: Option<String>,
        /// The same for windows, which have words of their own.
        pub waits_for: Option<ImportWait>,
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
    pub struct ImportWait {
        pub why: ImportWhy,
        pub with: Option<String>,
    }
    pub struct ImportProblem {
        pub of: ImportKind,
        pub outside: Option<String>,
        pub name: Option<String>,
        pub why: Option<ImportWhy>,
        pub with: Option<String>,
        pub says: String,
    }
    /// Newest first.
    pub struct CrmImportOutput {
        pub runs: Vec<ImportRun>,
    }
}
impl ImportWhy {
    /// For those who read no other language: agents, a terminal, a log.
    pub fn says(self, with: Option<&str>) -> String {
        let with = with.unwrap_or("something");
        match self {
            Self::KeyNotReleased => "Release the key to this connection, then go on.".into(),
            Self::KeyHost => "Store the key again with the host api.hubapi.com.".into(),
            Self::KeyWrong => {
                "HubSpot does not accept the key. Store a new one, then go on.".into()
            }
            Self::NoRight => {
                format!("The key has no right to read this. Add {with} to it in HubSpot.")
            }
            Self::NoLinks => {
                format!("The key has no right to read what belongs to it. Add {with} to it in HubSpot, then import again.")
            }
            Self::SignedOut => "Sign in again, then go on.".into(),
            Self::NoAnswer => "HubSpot does not answer. Zack tries again by itself.".into(),
            Self::DayOver => {
                "The requests of today are used up in HubSpot. Zack goes on by itself.".into()
            }
            Self::NoName => "It has no name.".into(),
            Self::AboutNobody => "It is about nobody who is here.".into(),
            Self::Removed => "Somebody removed it here, so it stays away.".into(),
            Self::KeptHere => format!("Both sides changed {with}. What is in Zack stays."),
            Self::SeveralFit => "Several records here fit, so Zack made a new one.".into(),
            Self::FitsTwo => {
                "It fits two records here. Merge them or correct it, then import again.".into()
            }
            Self::Twice => format!("The id {with} is there twice. Zack took the first line."),
            Self::Second => format!("Two columns say something else for {with}. Zack took the first."),
            Self::AdminOnly => format!("Only an admin can make {with}."),
            Self::BadValue => format!("The value for {with} does not fit there."),
            Self::OtherScope => "It would show something private to everybody, or hide something from them, so it stays as it is.".into(),
            Self::Cut => "The text was too long and is cut.".into(),
            Self::Missing => format!("It points at {with}, which does not come over."),
            Self::TooMany => format!("There are too many already, so {with} stays there."),
            Self::Files => format!("{with} files stay in HubSpot."),
            Self::Parents => "Which company belongs to which stays in HubSpot.".into(),
            Self::ChangedSince => "Somebody changed it since, so it stays.".into(),
            Self::UsedSince => "Something else needs it since, so it stays.".into(),
        }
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
                (1..=1000).contains(&width)
                    && r.rows.len() <= 500
                    && r.rows.iter().all(|line| line.len() <= width)
            })
    }
}
