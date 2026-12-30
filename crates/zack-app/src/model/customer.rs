//! Whom an issue is about, said with one name: a firm, or a person without one. The issue itself can
//! name several people, firms and deals.
use super::*;
use zack_proto::Scope;

impl Db {
    /// The firm, the person or the deal with this ID, by the ID it has here. Nobody finds here what
    /// is archived or belongs to somebody else.
    pub fn customer(&self, id: &str) -> Option<RecordId> {
        let firm = self.company(id).map(|c| (CrmKind::Company, &c.id));
        let person = || self.contact(id).map(|c| (CrmKind::Contact, &c.id));
        let deal = || self.deal(id).map(|d| (CrmKind::Deal, &d.id));
        let (kind, id) = firm.or_else(person).or_else(deal)?;
        Some(RecordId::new(kind, id))
    }
    /// The main firm of a person.
    pub fn firm_of(&self, person: &Contact) -> Option<&Rec<Company>> {
        person.companies.iter().find_map(|id| self.company(id))
    }
    /// The one customer that a list, a group and a chip name.
    pub fn customer_of(&self, i: &Issue) -> Option<RecordId> {
        if i.about.is_empty() {
            return None;
        }
        let of = |kind| i.about.iter().filter(move |r| r.kind == kind);
        let firm = |c: &Rec<Company>| RecordId::new(CrmKind::Company, &c.id);
        let person = |c: &Contact| match self.firm_of(c) {
            Some(c) => firm(c),
            None => RecordId::new(CrmKind::Contact, &c.id),
        };
        let named = of(CrmKind::Company).find_map(|r| self.company(&r.id));
        if let Some(c) = named {
            return Some(firm(c));
        }
        let named = of(CrmKind::Contact).find_map(|r| self.contact(&r.id));
        if let Some(c) = named {
            return Some(person(c));
        }
        let d = of(CrmKind::Deal).find_map(|r| self.deal(&r.id))?;
        let id = |id: &Id| id.to_string();
        let mut firms = d.companies.iter().flatten();
        let mut people = d.contacts.iter().flatten();
        let named = firms.find_map(|c| self.company(&id(c))).map(firm);
        let named = named.or_else(|| people.find_map(|c| self.contact(&id(c))).map(person));
        Some(named.unwrap_or_else(|| RecordId::new(CrmKind::Deal, &d.id)))
    }
    /// Whom somebody chose for it: the person, where [`Db::customer_of`] names their firm.
    pub fn chosen_for(&self, i: &Issue) -> Option<RecordId> {
        let mut all = i.about.iter().filter(|r| r.kind == CrmKind::Contact);
        let person = all.find_map(|r| self.contact(&r.id));
        let person = person.map(|c| RecordId::new(CrmKind::Contact, &c.id));
        person.or_else(|| self.customer_of(i))
    }
    /// What an issue for this customer is about: with a person also their firm, with a deal whom it
    /// is with.
    pub fn as_customer(&self, r: &RecordId) -> Vec<RecordId> {
        let mut all = vec![r.clone()];
        match r.kind {
            CrmKind::Contact => {
                let firm = self.contact(&r.id).and_then(|c| self.firm_of(c));
                all.extend(firm.map(|c| RecordId::new(CrmKind::Company, &c.id)));
            }
            CrmKind::Deal => {
                let Some(d) = self.deal(&r.id) else {
                    return vec![];
                };
                let person = d.contacts.iter().flatten().next();
                let firm = d.companies.iter().flatten().next();
                all.extend(person.map(|id| RecordId::new(CrmKind::Contact, id.to_string())));
                all.extend(firm.map(|id| RecordId::new(CrmKind::Company, id.to_string())));
            }
            CrmKind::Company | CrmKind::Task => {}
        }
        all.retain(|r| self.record_name(r).is_some());
        all.sort();
        all
    }
    /// Whether an issue belongs to one of these, as the server asks it: a firm has the issues of its
    /// people and its deals as well.
    pub fn is_about(&self, i: &Issue, ids: &[String]) -> bool {
        if i.about.is_empty() {
            return false;
        }
        let ids: Vec<Id> = ids.iter().map(|id| wire_id(id)).collect();
        let has = |all: &Option<Vec<Id>>| all.iter().flatten().any(|id| ids.contains(id));
        i.about.iter().any(|r| {
            ids.contains(&wire_id(&r.id))
                || match r.kind {
                    CrmKind::Contact => self
                        .contact(&r.id)
                        .is_some_and(|c| c.companies.iter().any(|c| ids.contains(&wire_id(c)))),
                    CrmKind::Deal => self
                        .deal(&r.id)
                        .is_some_and(|d| has(&d.companies) || has(&d.contacts)),
                    CrmKind::Company | CrmKind::Task => false,
                }
        })
    }
    /// Only whoever added it sees it, so an issue for everybody cannot name it.
    pub fn is_private_customer(&self, r: &RecordId) -> bool {
        match r.kind {
            CrmKind::Contact => self.contact(&r.id).is_some_and(|c| c.private),
            CrmKind::Company => self
                .company(&r.id)
                .is_some_and(|c| c.scope == Scope::Private),
            CrmKind::Deal => self.deal(&r.id).is_some_and(|d| d.scope == Scope::Private),
            CrmKind::Task => false,
        }
    }
    /// The customers of these issues, by their names.
    pub fn customers_of<'a>(&self, all: impl Iterator<Item = &'a Issue>) -> Vec<RecordId> {
        let mut found: Vec<_> = all.filter_map(|i| self.customer_of(i)).collect();
        found.sort();
        found.dedup();
        found.sort_by_cached_key(|r| self.record_name(r).map(super::sorts_as));
        found
    }
}
