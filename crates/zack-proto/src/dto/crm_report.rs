//! What a team sells, one page of it.
use super::*;

record! {
    pub struct CrmReportInput {
        /// This year, if they are left out.
        pub from: Option<Date>,
        /// The last day, included.
        pub to: Option<Date>,
        pub owner: Option<Id>,
        pub pipeline: Option<Id>,
    }
    /// Sums never mix currencies: there is one for each.
    pub struct CrmReportOutput {
        pub from: Date,
        pub to: Date,
        /// Deals that were won, lost and made in this time, and what is open now.
        pub won: ReportSum,
        pub lost: ReportSum,
        pub created: ReportSum,
        pub open: ReportSum,
        pub weighted: Vec<Money>,
        /// How long the won ones took from the first day.
        pub days_to_win: Option<f64>,
        pub months: Vec<ReportMonth>,
        pub stages: Vec<ReportStage>,
        pub people: Vec<ReportPerson>,
        pub reasons: Vec<ReportReason>,
    }
    pub struct ReportSum {
        pub count: u32,
        pub money: Vec<Money>,
    }
    pub struct ReportMonth {
        /// Its first day.
        pub month: Date,
        pub won: Vec<Money>,
        /// Open deals that should close in it, whole and weighted.
        pub open: Vec<Money>,
        pub weighted: Vec<Money>,
        pub goal: Option<Vec<Money>>,
    }
    pub struct ReportStage {
        pub pipeline: Id,
        pub stage: Id,
        pub now: ReportSum,
        /// How many came to it in this time, and how many of them went on or were won.
        pub came: u32,
        pub went_on: u32,
        /// How long they stay, on average.
        pub days: Option<f64>,
    }
    pub struct ReportPerson {
        /// Nobody, if it is left out.
        pub person: Option<Id>,
        pub won: ReportSum,
        pub lost: ReportSum,
        pub open: ReportSum,
        pub goal: Option<Vec<Money>>,
        pub notes: u32,
        pub calls: u32,
        pub emails: u32,
        pub meetings: u32,
        pub tasks: u32,
    }
    pub struct ReportReason {
        /// Nobody said why, if it is left out.
        pub reason: Option<String>,
        pub lost: ReportSum,
    }
}
