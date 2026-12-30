//! How a team works with its customers: the settings, the pipelines and its own fields.
//!
//! Settings and the first pipeline are made on first use. A pipeline is one record with its stages
//! in it, and a deal names one of them, so a stage only goes once its deals have another place.
use crate::access::{Get, Viewer, db, json, object, refuse, rows_by_id, wire, wrong};
use crate::contacts::some;
use crate::projects::guard;
use crate::sync::{Audience, Frame, Origin, diff, hint, next_seq};
use crate::{Call, Core, Tx, company_visible, contact_visible, deal_visible};
use sqlx::{Row, postgres::PgRow};
use std::collections::{BTreeMap, BTreeSet};
use zack_i18n::{I18N, KEYS, Key};
use zack_proto::{ErrorCode::*, crm_fields, *};

/// The largest amount in cents. Ten thousand of them still fit into one sum.
pub(crate) const MOST: i64 = 100_000_000_000_000;

// ---- Reading ----

fn gone(row: &PgRow) -> bool {
    row.get::<Option<Time>, _>("archived_at").is_some()
}
fn pipeline(row: &PgRow) -> Result<Pipeline, ErrorCode> {
    Ok(Pipeline {
        id: row.get("id"),
        rev: row.rev_of("rev")?,
        name: row.get("name"),
        position: row.get("position"),
        stages: row.document("stages")?.ok_or(Unavailable)?,
        archived: gone(row),
    })
}
fn field(row: &PgRow) -> Result<Field, ErrorCode> {
    Ok(Field {
        id: row.get("id"),
        rev: row.rev_of("rev")?,
        of: row.code("of")?,
        key: row.get("key"),
        name: row.get("name"),
        r#type: row.code("type")?,
        options: some(row.document("options")?.unwrap_or_default()),
        position: row.get("position"),
        archived: gone(row),
    })
}

/// Those with these ids, or all of them in the order in which they are shown. Archived ones too:
/// deals of last year still stand in their pipeline.
pub(crate) async fn pipelines(
    tx: &mut Tx<'_>,
    workspace: Id,
    ids: Option<&[Id]>,
) -> Result<Vec<Pipeline>, ErrorCode> {
    sqlx::query(
        "SELECT * FROM crm_pipelines WHERE workspace_id=$1 AND ($2::uuid[] IS NULL OR id=ANY($2))
         ORDER BY position,created_at,id",
    )
    .bind(workspace)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?
    .iter()
    .map(pipeline)
    .collect()
}
/// The own fields with these ids, whoever asks.
pub(crate) async fn stored_fields(
    tx: &mut Tx<'_>,
    workspace: Id,
    ids: &[Id],
) -> Result<Vec<Field>, ErrorCode> {
    let sql = "SELECT * FROM crm_fields WHERE workspace_id=$1 AND id=ANY($2)";
    let rows = rows_by_id(tx, workspace, ids, sql).await?;
    rows.iter().map(field).collect()
}
/// The own fields of one kind of record, or of all. Those that are off are there as well, because
/// the records still hold their values.
pub(crate) async fn fields(
    tx: &mut Tx<'_>,
    workspace: Id,
    of: Option<CrmKind>,
) -> Result<Vec<Field>, ErrorCode> {
    sqlx::query(
        "SELECT * FROM crm_fields WHERE workspace_id=$1 AND ($2::text IS NULL OR of=$2)
         ORDER BY of,position,created_at,id",
    )
    .bind(workspace)
    .bind(of.as_ref().map(wire))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?
    .iter()
    .map(field)
    .collect()
}
/// None before the first use.
pub(crate) async fn settings(
    tx: &mut Tx<'_>,
    workspace: Id,
) -> Result<Option<CrmSettings>, ErrorCode> {
    let row = sqlx::query("SELECT * FROM crm_settings WHERE workspace_id=$1 AND id=$1")
        .bind(workspace)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    let mail = crate::crm::mail::stored(tx, workspace).await?;
    row.map(|row| {
        Ok(CrmSettings {
            id: row.get("id"),
            rev: row.rev_of("rev")?,
            currency: row.get("currency"),
            company_by_mail: row.get("company_by_mail"),
            mail,
        })
    })
    .transpose()
}

pub async fn crm_setup(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: CrmSetupInput,
) -> Result<CrmSetupOutput, ErrorCode> {
    let workspace = Viewer::load(tx, call.auth).await?.workspace;
    let deals = matches!(input.of, None | Some(CrmKind::Deal));
    Ok(CrmSetupOutput {
        settings: settings(tx, workspace).await?.ok_or(Unavailable)?,
        pipelines: if deals {
            pipelines(tx, workspace, None).await?
        } else {
            vec![]
        },
        fields: fields(tx, workspace, input.of).await?,
    })
}

// ---- The first use ----

/// What every team starts with: the stages that a contact had in 1.0, in the same order. The names
/// are words of the team from then on, so they can be changed.
const FIRST: [(Key, StageKind); 5] = [
    (Key::named(KEYS, "crm_first.lead"), StageKind::Open),
    (Key::named(KEYS, "crm_first.talking"), StageKind::Open),
    (Key::named(KEYS, "crm_first.offer"), StageKind::Open),
    (Key::named(KEYS, "crm_first.won"), StageKind::Won),
    (Key::named(KEYS, "crm_first.lost"), StageKind::Lost),
];
fn first(language: Option<&str>) -> (&'static str, [&'static str; 5]) {
    let language = zack_i18n::for_accept_language(language.unwrap_or_default());
    let word = |key| I18N.text_in(language, key);
    let name = word(Key::named(KEYS, "crm_first.pipeline"));
    (name, FIRST.map(|(key, _)| word(key)))
}
/// The language of the person behind this member, if they ever said it.
pub(super) async fn language(tx: &mut Tx<'_>, p: AuthContext) -> Result<Option<String>, ErrorCode> {
    sqlx::query_scalar(
        "SELECT h.digest_language FROM actors a JOIN actors h ON h.workspace_id=$1 AND h.id=coalesce(a.owner_id,a.id)
         WHERE a.workspace_id=$1 AND a.id=$2",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .fetch_optional(&mut **tx)
    .await
    .map(Option::flatten)
    .map_err(db)
}

/// The language that most of the team speaks, as far as anybody said it.
async fn common(tx: &mut Tx<'_>, workspace: Id) -> Result<Option<String>, ErrorCode> {
    sqlx::query_scalar(
        "SELECT left(digest_language,2) FROM actors WHERE workspace_id=$1 AND kind='human' AND digest_language IS NOT NULL
         GROUP BY 1 ORDER BY count(*) DESC,min(created_at) LIMIT 1",
    )
    .bind(workspace)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)
}
async fn ready(tx: &mut Tx<'_>, workspace: Id) -> Result<bool, ErrorCode> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM crm_settings WHERE workspace_id=$1) AND EXISTS(SELECT FROM crm_pipelines WHERE workspace_id=$1)",
    )
    .bind(workspace)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

/// Makes the settings and the first pipeline if they are missing, and customers of the contacts that
/// a team brings from 1.0. The caller holds the workspace lock, so two servers do this one after the
/// other and the second finds everything there. Every write that makes a customer calls it first.
pub(crate) async fn first_use(tx: &mut Tx<'_>, p: AuthContext) -> Result<bool, ErrorCode> {
    if ready(tx, p.workspace).await? {
        return Ok(false);
    }
    let language = language(tx, p).await?;
    make(tx, p.workspace, language).await
}
/// The same for the sweep, which nobody asks: a team that comes from 1.0 finds its customers there.
/// How many contacts it had.
pub(crate) async fn bring(tx: &mut Tx<'_>, workspace: Id) -> Result<u32, ErrorCode> {
    let contacts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM contacts WHERE workspace_id=$1 AND NOT EXISTS(SELECT FROM crm_pipelines WHERE workspace_id=$1)",
    )
    .bind(workspace)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if contacts > 0 {
        let language = common(tx, workspace).await?;
        make(tx, workspace, language).await?;
    }
    contacts.try_into().map_err(|_| Unavailable)
}
async fn make(tx: &mut Tx<'_>, workspace: Id, language: Option<String>) -> Result<bool, ErrorCode> {
    let mut frame = Frame::default();
    let made = sqlx::query(
        "INSERT INTO crm_settings(workspace_id,id) VALUES($1,$1) ON CONFLICT DO NOTHING",
    )
    .bind(workspace)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let mut new = made.rows_affected() > 0;
    if new {
        frame.upsert("crm_settings", workspace, Rev::from(1));
    }
    let (name, words) = first(language.as_deref());
    let stages: Vec<DealStage> = words
        .iter()
        .zip(FIRST)
        .map(|(name, (_, kind))| {
            Ok(DealStage {
                id: Id::new_v4(),
                name: Short::new(name).ok_or(Unavailable)?,
                kind,
            })
        })
        .collect::<Result<_, ErrorCode>>()?;
    // The first revision says that nobody's language was known, see `unsettled`.
    let rev = 1 + i64::from(language.is_some());
    let made: Option<Id> = sqlx::query_scalar(
        "INSERT INTO crm_pipelines(workspace_id,name,stages,rev) SELECT $1,$3,$2,$4
         WHERE NOT EXISTS(SELECT FROM crm_pipelines WHERE workspace_id=$1) RETURNING id",
    )
    .bind(workspace)
    .bind(json(&stages)?)
    .bind(name)
    .bind(rev)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    if let Some(id) = made {
        frame.upsert("crm_pipeline", id, Rev::new(rev)?);
        new = true;
        super::upgrade::customers(tx, workspace, (id, &stages), &mut frame).await?;
    }
    if new {
        crate::backlinks::separate_timelines(tx, workspace, &mut frame).await?;
    }
    frame.stage_any(tx, nobody(workspace)).await?;
    Ok(new)
}
/// The first pipeline while it waits for somebody whose language is known: made for one whose
/// language is not, touched by nobody, and without a deal but the ones that came from 1.0 with it.
/// Then their words replace the English ones.
async fn unsettled(tx: &mut Tx<'_>, workspace: Id) -> Result<Option<Pipeline>, ErrorCode> {
    let mut all = pipelines(tx, workspace, None).await?;
    let one = if all.len() == 1 { all.pop() } else { None };
    let (name, words) = first(None);
    let same = |p: &Pipeline| {
        let stages = p.stages.iter().map(|s| (&*s.name, s.kind));
        let english = words
            .iter()
            .zip(FIRST)
            .map(|(word, (_, kind))| (*word, kind));
        p.rev == Rev::from(1) && !p.archived && p.name == name && stages.eq(english)
    };
    let Some(one) = one.filter(same) else {
        return Ok(None);
    };
    let deals: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM deals d JOIN crm_pipelines p ON p.workspace_id=$1 AND p.id=d.pipeline_id
           WHERE d.workspace_id=$1 AND (d.rev>1 OR d.source IS NOT NULL OR d.created_at>=p.created_at))",
    )
    .bind(workspace)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    Ok((!deals).then_some(one))
}
async fn settle(tx: &mut Tx<'_>, p: AuthContext) -> Result<bool, ErrorCode> {
    let Some(language) = language(tx, p).await? else {
        return Ok(false);
    };
    let Some(mut first_one) = unsettled(tx, p.workspace).await? else {
        return Ok(false);
    };
    let (name, words) = first(Some(&language));
    for (stage, word) in first_one.stages.iter_mut().zip(words) {
        stage.name = Short::new(word).ok_or(Unavailable)?;
    }
    let rev: i64 = sqlx::query_scalar(
        "UPDATE crm_pipelines SET name=$3,stages=$4,rev=rev+1,updated_at=now() WHERE workspace_id=$1 AND id=$2 RETURNING rev",
    )
    .bind(p.workspace)
    .bind(first_one.id)
    .bind(name)
    .bind(json(&first_one.stages)?)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let mut frame = Frame::default();
    frame.upsert("crm_pipeline", first_one.id, Rev::new(rev)?);
    frame.stage_any(tx, nobody(p.workspace)).await?;
    Ok(true)
}
/// Nobody did this, it is only there from now on.
fn nobody(workspace: Id) -> Origin {
    Origin {
        workspace,
        actor: Id::nil(),
        connection: None,
    }
}
/// The first use through a question, which writes nothing itself. Runs before its transaction.
pub(crate) async fn begin(core: &Core, p: AuthContext) -> Result<(), ErrorCode> {
    {
        let mut tx = core.read(p).await?;
        Viewer::load(&mut tx, p).await?;
        let ready = ready(&mut tx, p.workspace).await?
            && (language(&mut tx, p).await?.is_none()
                || unsettled(&mut tx, p.workspace).await?.is_none());
        // The question itself is refused if the team does not use this part.
        if ready
            || crate::parts::check(&mut tx, p.workspace, "crm.setup")
                .await
                .is_err()
        {
            crate::access::because(None);
            return Ok(());
        }
    }
    let (mut tx, _) = core.write(p).await?;
    if first_use(&mut tx, p).await? || settle(&mut tx, p).await? {
        let seq = next_seq(&mut tx, p.workspace).await?;
        let hint = hint(&mut tx, p.workspace, seq).await?;
        tx.commit().await.map_err(db)?;
        core.publish_hint(hint);
    }
    Ok(())
}

// ---- Own fields ----

/// What a patch makes of the own fields of a record.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Checked {
    pub values: FieldValues,
    /// Keys that no field ever had. They are left out: a save refuses them by name, an import says so.
    pub unknown: Vec<String>,
    /// Members that a new value names. Whoever calls has to know that they are there.
    pub people: Vec<Id>,
}

/// The own fields of a record after a change: `values` is what it holds now, `patch` what is sent,
/// `own` the fields of its kind with those that are off. The first two come from [`fields`] and the
/// record, so an import asks once and checks thousands.
///
/// A field that is off keeps its value, and so does a record that holds an option nobody can choose
/// any more. All that is wrong is named at once.
///
/// Ported from `validate_payload` and `_coerce_value` in `backend/common/custom_fields.py` of
/// Django-CRM (MIT, 79119dac).
pub(crate) fn check_fields(
    own: &[Field],
    patch: &FieldPatch,
    values: Option<&FieldValues>,
) -> Result<Checked, ErrorCode> {
    let mut done = Checked {
        values: values.cloned().unwrap_or_default(),
        ..Checked::default()
    };
    let mut wrong = vec![];
    for (key, value) in patch {
        let Some(field) = own.iter().find(|f| f.key == *key) else {
            done.unknown.push(key.clone());
            continue;
        };
        // What is off stays as it is. A computer that was offline may not know yet that it is.
        if field.archived {
            continue;
        }
        let held = done.values.get(key);
        if value.as_ref() == held {
            continue;
        }
        match value.as_ref().map(|v| fit(field, v, held)) {
            None | Some(Ok(None)) => {
                done.values.remove(key);
            }
            Some(Ok(Some(value))) => {
                if let (FieldType::Person, FieldValue::Text(id)) = (field.r#type, &value) {
                    done.people.extend(id.parse::<Id>().ok());
                }
                done.values.insert(key.clone(), value);
            }
            Some(Err(takes)) => wrong.push(format!("fields.{key} takes {takes}")),
        }
    }
    if !wrong.is_empty() {
        return Err(refuse(
            InvalidInput,
            format!("{}.", wrong.join(", ")),
            "Read crm.setup for the type and the options of each field.",
        ));
    }
    Ok(done)
}
/// The value as it is stored, nothing for an empty one, or what the field takes instead.
fn fit(
    field: &Field,
    value: &FieldValue,
    held: Option<&FieldValue>,
) -> Result<Option<FieldValue>, String> {
    use FieldType::*;
    // An option that nobody can choose any more stays where it is.
    let stays = |key: &Short<180>| matches!(held, Some(FieldValue::Many(old)) if old.contains(key));
    let mut known = field.clone();
    if let (Choices, FieldValue::Many(all)) = (field.r#type, value) {
        for key in all.iter().filter(|key| stays(key)) {
            let old = Short::new(key).map(|key| FieldOption {
                key,
                name: Short::default(),
            });
            known.options.get_or_insert_default().extend(old);
        }
    }
    let good = match (field.r#type, value) {
        // Postgres has no zero character in a text.
        (_, FieldValue::Text(t)) if t.contains('\0') => false,
        (Money, FieldValue::Number(n)) => n.abs() <= MOST as f64,
        (Mail, FieldValue::Text(t)) => t.is_empty() || mail(t),
        (Link, FieldValue::Text(t)) => link(t),
        _ => true,
    };
    if let Some(value) = good
        .then(|| crm_fields::accept(&known, value).ok())
        .flatten()
    {
        return Ok(value);
    }
    let options = || {
        let all = field.options.iter().flatten();
        let keys: Vec<&str> = all.map(|o| &*o.key).collect();
        keys.join(", ")
    };
    Err(match field.r#type {
        Text | Long | Phone => "text".into(),
        Number | Percent => "a number".into(),
        Money => "whole cents".into(),
        Date => "a day like 2026-12-29".into(),
        Moment => "a moment like 2026-12-29T14:00:00Z".into(),
        Yesno => "true or false".into(),
        Choice => format!("one of {}", options()),
        Choices => format!("a list of {}", options()),
        Mail => "a mail address".into(),
        Link => "a web address".into(),
        Person => "the id of a member".into(),
    })
}
fn mail(text: &str) -> bool {
    let whole = text.len() <= 254 && !text.contains(|c: char| c.is_whitespace() || c == ',');
    whole
        && text
            .split_once('@')
            .is_some_and(|(who, at)| !who.is_empty() && !at.is_empty() && !at.contains('@'))
}
/// An address that a browser opens as a page. Everything else that has a scheme runs or reads something.
fn link(text: &str) -> bool {
    if text.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return false;
    }
    match text.split_once(':') {
        Some((scheme, _)) => {
            let scheme = scheme.to_ascii_lowercase();
            scheme == "http" || scheme == "https" || scheme.contains(['.', '/'])
        }
        None => true,
    }
}
/// Refuses members that are not there, or not any more.
pub(crate) async fn members(
    tx: &mut Tx<'_>,
    workspace: Id,
    people: &[Id],
) -> Result<(), ErrorCode> {
    let all: BTreeSet<Id> = people.iter().copied().collect();
    if all.is_empty() {
        return Ok(());
    }
    let all: Vec<Id> = all.into_iter().collect();
    let here: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM actors WHERE workspace_id=$1 AND id=ANY($2) AND enabled AND archived_at IS NULL",
    )
    .bind(workspace)
    .bind(&all)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if here == all.len() as i64 {
        return Ok(());
    }
    Err(refuse(
        InvalidInput,
        "Somebody who is named here is not a member any more.".into(),
        "Read directory for the members.",
    ))
}
/// [`check_fields`] for one record of the running save, with everything it needs from the database.
pub(crate) async fn own_fields(
    tx: &mut Tx<'_>,
    workspace: Id,
    of: CrmKind,
    patch: Option<&FieldPatch>,
    values: Option<&FieldValues>,
) -> Result<FieldValues, ErrorCode> {
    let Some(patch) = patch else {
        return Ok(values.cloned().unwrap_or_default());
    };
    let own = fields(tx, workspace, Some(of)).await?;
    let done = check_fields(&own, patch, values)?;
    if !done.unknown.is_empty() {
        return Err(refuse(
            InvalidInput,
            format!("There is no field {}.", done.unknown.join(", ")),
            "Read crm.setup for the keys.",
        ));
    }
    members(tx, workspace, &done.people).await?;
    Ok(done.values)
}

/// What a view of customers asks for, as it is stored. Everything new in it is there, and nothing of
/// it can be a customer, so a shared view never names a private one. What was in the view before
/// stays, also when a stage or a label is gone by now.
pub(crate) async fn shows(
    tx: &mut Tx<'_>,
    workspace: Id,
    old: Option<&Customers>,
    mut new: Customers,
) -> Result<Customers, ErrorCode> {
    type Ids = fn(&Customers) -> &Option<Vec<Id>>;
    let fresh = |of: Ids| -> Vec<Id> {
        let held = old.and_then(|o| of(o).as_ref());
        let all = of(&new).iter().flatten().copied();
        all.filter(|id| !held.is_some_and(|h| h.contains(id)))
            .collect()
    };
    let wrong = || wrong("customers");
    let stages = fresh(|c| &c.stages);
    if !stages.is_empty() {
        let all = pipelines(tx, workspace, None).await?;
        let there = |id: &Id| all.iter().any(|p| p.stages.iter().any(|s| s.id == *id));
        if !stages.iter().all(there) {
            return Err(wrong());
        }
    }
    let projects = fresh(|c| &c.projects);
    let labels = fresh(|c| &c.labels);
    if crate::projects::projects(tx, workspace, &projects)
        .await?
        .len()
        != projects.len()
        || crate::projects::labels(tx, workspace, &labels).await?.len() != labels.len()
    {
        return Err(wrong());
    }
    let mut people = vec![];
    for one in new.owners.iter().flatten() {
        let held = old.and_then(|o| o.owners.as_ref());
        if let Whose::Person(id) = one
            && !held.is_some_and(|h| h.contains(one))
        {
            people.push(*id);
        }
    }
    let asked = new.fields.as_mut();
    let ids: Vec<Id> = asked.iter().flat_map(|f| f.keys().copied()).collect();
    let own = stored_fields(tx, workspace, &ids).await?;
    for (id, values) in asked.into_iter().flatten() {
        if old.and_then(|o| o.fields.as_ref()?.get(id)) == Some(values) {
            continue;
        }
        let mut field = own.iter().find(|f| f.id == *id).ok_or_else(wrong)?.clone();
        // One of several is asked for like the only one.
        if field.r#type == FieldType::Choices {
            field.r#type = FieldType::Choice;
        }
        for value in values {
            *value = fit(&field, value, None).ok().flatten().ok_or_else(wrong)?;
            if let (FieldType::Person, FieldValue::Text(id)) = (field.r#type, &*value) {
                people.extend(id.parse::<Id>().ok());
            }
        }
    }
    members(tx, workspace, &people).await?;
    Ok(new)
}

// ---- Saving ----

pub async fn crm_save(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: CrmSaveInput,
) -> Result<CrmSaveOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let mut done = CrmSaveOutput {
        field: None,
        pipeline: None,
        settings: None,
    };
    if !viewer.admin {
        return Err(refuse(
            Forbidden,
            "Fields, pipelines and the settings for customers are for admins.".into(),
            "Ask an owner or an admin of the workspace.",
        ));
    }
    first_use(tx, call.auth).await?;
    if let Some(edit) = input.field {
        done.field = Some(field_save(tx, call, &viewer, edit).await?);
    } else if let Some(edit) = input.pipeline {
        done.pipeline = Some(pipeline_save(tx, call, &viewer, edit).await?);
    } else if let Some(edit) = input.settings {
        done.settings = Some(settings_save(tx, call, &viewer, edit).await?);
    }
    Ok(done)
}

/// One event for one record that is on every computer.
async fn record<T: serde::Serialize>(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    (kind, id): (&str, Id),
    before: Option<&T>,
    after: &T,
    mut frame: Frame,
) -> Result<(), ErrorCode> {
    let subject = object(kind, id);
    let before = before.map(json).transpose()?;
    let after = json(after)?;
    let rev = after["rev"].as_str().ok_or(Unavailable)?.parse()?;
    let changes = diff(&subject, before.as_ref(), Some(&after));
    // What is off stays with its flag: records still name it.
    frame.upsert(kind, id, rev);
    let all = Audience::workspace();
    frame.event("crm.save", vec![subject], changes, true, all);
    frame.stage(tx, call.auth).await
}

async fn settings_save(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    edit: CrmSettingsEdit,
) -> Result<CrmSettings, ErrorCode> {
    let workspace = viewer.workspace;
    let before = settings(tx, workspace).await?.ok_or(Unavailable)?;
    guard(edit.expected, Some(before.rev))?;
    sqlx::query(
        "UPDATE crm_settings SET currency=COALESCE($2,currency),company_by_mail=COALESCE($3,company_by_mail),
           rev=rev+1,updated_at=now() WHERE workspace_id=$1 AND id=$1",
    )
    .bind(workspace)
    .bind(edit.currency.as_deref())
    .bind(edit.company_by_mail)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    if edit.new_mail == Some(true) {
        crate::crm::mail::replace(call.core, tx, workspace).await?;
    }
    let saved = settings(tx, workspace).await?.ok_or(Unavailable)?;
    record(
        tx,
        call,
        ("crm_settings", workspace),
        Some(&before),
        &saved,
        Frame::default(),
    )
    .await?;
    Ok(saved)
}

/// The place behind all others.
async fn last(
    tx: &mut Tx<'_>,
    workspace: Id,
    table: &str,
    of: Option<CrmKind>,
) -> Result<f64, ErrorCode> {
    let kind = if of.is_some() {
        "of=$2"
    } else {
        "$2::text IS NULL"
    };
    sqlx::query_scalar(&format!(
        "SELECT COALESCE(max(position)+1000,0) FROM {table} WHERE workspace_id=$1 AND {kind}"
    ))
    .bind(workspace)
    .bind(of.as_ref().map(wire))
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

/// Whether what is stored for one type can stay as it is for another.
fn alike(from: FieldType, to: FieldType) -> bool {
    use FieldType::*;
    from == to
        || matches!(to, Text | Long) && matches!(from, Text | Long | Mail | Phone | Link)
        || matches!((from, to), (Number, Percent) | (Percent | Money, Number))
}
async fn field_save(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    edit: FieldEdit,
) -> Result<Field, ErrorCode> {
    let workspace = viewer.workspace;
    let before = stored_fields(tx, workspace, &[edit.id]).await?.pop();
    let old = before.as_ref();
    guard(edit.expected, old.map(|f| f.rev))?;
    let of = old.map(|f| f.of).or(edit.of).ok_or_else(|| wrong("of"))?;
    if of == CrmKind::Task || edit.of.is_some_and(|new| new != of) {
        return Err(wrong("of"));
    }
    let sent = edit.key.map(|k| k.to_string());
    let key = old.map(|f| f.key.clone()).or(sent.clone());
    let key = key.ok_or_else(|| wrong("key"))?;
    if sent.is_some_and(|new| new != key) {
        return Err(wrong("key"));
    }
    let name = edit.name.map(|n| n.to_string());
    let name = name
        .or(old.map(|f| f.name.clone()))
        .ok_or_else(|| wrong("name"))?;
    let kind = edit
        .r#type
        .or(old.map(|f| f.r#type))
        .ok_or_else(|| wrong("type"))?;
    if old.is_none() {
        let all = fields(tx, workspace, Some(of)).await?;
        if all.iter().any(|f| f.key == key) {
            return Err(refuse(
                InvalidTransition,
                format!("There is a field with the key {key} already."),
                "Change that one, or bring it back with archived false if it is off.",
            ));
        }
        // As many as one save of a record can carry.
        if all.len() >= 300 {
            return Err(TooLarge);
        }
    }
    if old.is_some_and(|f| !alike(f.r#type, kind))
        && let Some(seen) = used(tx, viewer, of, &key).await?
    {
        return Err(blocked(
            seen,
            format!("{name} has values already, and they do not fit another type."),
            "Make a new field and switch this one off.",
        ));
    }
    let options = match edit.options {
        Some(new) => new,
        None => old.and_then(|f| f.options.clone()),
    };
    let chosen = matches!(kind, FieldType::Choice | FieldType::Choices);
    let options = options.filter(|_| chosen).unwrap_or_default();
    let keys: BTreeSet<&str> = options.iter().map(|o| &*o.key).collect();
    if chosen && options.is_empty() || keys.len() != options.len() {
        return Err(wrong("options"));
    }
    let position = match edit.position.or(old.map(|f| f.position)) {
        Some(position) => position,
        None => last(tx, workspace, "crm_fields", Some(of)).await?,
    };
    let archived = edit.archived.unwrap_or(old.is_some_and(|f| f.archived));
    let row = sqlx::query(
        "INSERT INTO crm_fields AS f(workspace_id,id,of,key,name,type,options,position,archived_at)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,CASE WHEN $9 THEN now() END)
         ON CONFLICT(workspace_id,id) DO UPDATE SET name=excluded.name,type=excluded.type,options=excluded.options,
           position=excluded.position,archived_at=CASE WHEN $9 THEN COALESCE(f.archived_at,now()) END,rev=f.rev+1,updated_at=now() RETURNING *",
    )
    .bind(workspace)
    .bind(edit.id)
    .bind(wire(&of))
    .bind(key)
    .bind(name)
    .bind(wire(&kind))
    .bind(json(&options)?)
    .bind(position)
    .bind(archived)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let saved = field(&row)?;
    let subject = ("crm_field", saved.id);
    record(tx, call, subject, old, &saved, Frame::default()).await?;
    Ok(saved)
}
/// A refusal because records are in the way. Those that the caller cannot see are not counted out
/// loud, so nobody learns from it that there are any.
fn blocked(seen: bool, why: String, next: &'static str) -> ErrorCode {
    let why = match seen {
        true => why,
        false => "Records you cannot see may be in the way.".into(),
    };
    refuse(InvalidTransition, why, next)
}
/// Whether any record holds something under this key, and whether the caller sees one of them.
async fn used(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    of: CrmKind,
    key: &str,
) -> Result<Option<bool>, ErrorCode> {
    let (from, seen) = match of {
        CrmKind::Contact => ("contacts k", contact_visible!()),
        CrmKind::Company => ("companies c", company_visible!()),
        CrmKind::Deal => ("deals d", deal_visible!()),
        CrmKind::Task => return Ok(None),
    };
    sqlx::query_scalar(&format!(
        "SELECT bool_or({seen}) FROM {from} WHERE workspace_id=$1 AND fields ? $5"
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(key)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

async fn pipeline_save(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    edit: PipelineEdit,
) -> Result<Pipeline, ErrorCode> {
    let workspace = viewer.workspace;
    let all = pipelines(tx, workspace, None).await?;
    let old = all.iter().find(|p| p.id == edit.id);
    guard(edit.expected, old.map(|p| p.rev))?;
    let name = edit.name.map(|n| n.to_string());
    let name = name
        .or(old.map(|p| p.name.clone()))
        .ok_or_else(|| wrong("name"))?;
    let stages = edit.stages.or(old.map(|p| p.stages.clone()));
    let stages = stages.ok_or_else(|| wrong("stages"))?;
    let known: &[DealStage] = old.map_or(&[], |p| &p.stages);
    // A stage has an id of its own.
    let others = all.iter().filter(|p| p.id != edit.id);
    let others: BTreeSet<Id> = others.flat_map(|p| &p.stages).map(|s| s.id).collect();
    if stages.iter().any(|s| others.contains(&s.id)) {
        return Err(wrong("stages"));
    }
    let position = match edit.position.or(old.map(|p| p.position)) {
        Some(position) => position,
        None => last(tx, workspace, "crm_pipelines", None).await?,
    };
    let archived = edit.archived.unwrap_or(old.is_some_and(|p| p.archived));
    if archived && old.is_none_or(|p| !p.archived) {
        if !all.iter().any(|p| p.id != edit.id && !p.archived) {
            return Err(refuse(
                InvalidTransition,
                "This is the only pipeline.".into(),
                "Make another one first.",
            ));
        }
        let open: Option<bool> = sqlx::query_scalar(concat!(
            "SELECT bool_or(",
            deal_visible!(),
            ") FROM deals d WHERE d.workspace_id=$1 AND d.pipeline_id=$5 AND d.state='open' AND d.archived_at IS NULL"
        ))
        .bind(workspace)
        .bind(viewer.actor)
        .bind(viewer.owner)
        .bind(viewer.delegated)
        .bind(edit.id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        if let Some(seen) = open {
            return Err(blocked(
                seen,
                "There are open deals in this pipeline.".into(),
                "Win, lose or move them first.",
            ));
        }
    }
    let row = sqlx::query(
        "INSERT INTO crm_pipelines AS p(workspace_id,id,name,position,stages,archived_at)
         VALUES($1,$2,$3,$4,$5,CASE WHEN $6 THEN now() END)
         ON CONFLICT(workspace_id,id) DO UPDATE SET name=excluded.name,position=excluded.position,stages=excluded.stages,
           archived_at=CASE WHEN $6 THEN COALESCE(p.archived_at,now()) END,
           rev=p.rev+1,updated_at=now() RETURNING *",
    )
    .bind(workspace)
    .bind(edit.id)
    .bind(name)
    .bind(position)
    .bind(json(&stages)?)
    .bind(archived)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let saved = pipeline(&row)?;
    let moved = edit.moved.unwrap_or_default();
    let mut frame = Frame::default();
    rehome(tx, viewer, known, &saved, &moved, &mut frame).await?;
    let subject = ("crm_pipeline", saved.id);
    record(tx, call, subject, old, &saved, frame).await?;
    Ok(saved)
}

/// Deals of a stage that is not there any more go where `moved` says. Their clock runs on, because
/// nothing happened to them.
///
/// Ported from `deleteStage` in `src/features/pipelines/stageActions.ts` of warpdrive (MIT, 0040c18f):
/// deals have to be moved, never by themselves, and keep `stage_entered_at`.
async fn rehome(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    known: &[DealStage],
    saved: &Pipeline,
    moved: &BTreeMap<Id, Id>,
    frame: &mut Frame,
) -> Result<(), ErrorCode> {
    let now = |id: Id| saved.stages.iter().find(|s| s.id == id);
    for old in known {
        if let Some(new) = now(old.id)
            && new.kind == old.kind
        {
            continue;
        }
        let used: Option<bool> = sqlx::query_scalar(concat!(
            "SELECT bool_or(",
            deal_visible!(),
            ") FROM deals d WHERE d.workspace_id=$1 AND d.pipeline_id=$5 AND d.stage_id=$6"
        ))
        .bind(viewer.workspace)
        .bind(viewer.actor)
        .bind(viewer.owner)
        .bind(viewer.delegated)
        .bind(saved.id)
        .bind(old.id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        let Some(seen) = used else {
            continue;
        };
        if now(old.id).is_some() {
            return Err(blocked(
                seen,
                format!(
                    "There are deals in {}, so it stays open, won or lost as it is.",
                    &*old.name
                ),
                "Make a new stage and move them there.",
            ));
        }
        let to = moved.get(&old.id).and_then(|to| now(*to));
        let Some(to) = to.filter(|to| to.kind == old.kind) else {
            return Err(blocked(
                seen,
                format!("There are deals in {}.", &*old.name),
                "Say in moved to which other stage they go. It has to be open, won or lost like this one.",
            ));
        };
        let rows: Vec<super::deals::Follows> = sqlx::query_as(
            "WITH went AS (UPDATE deals SET stage_id=$4,rev=rev+1,updated_at=now()
                WHERE workspace_id=$1 AND pipeline_id=$2 AND stage_id=$3
                RETURNING id,rev,scope='private' AS private,creator_id)
             SELECT id,rev,private,creator_id FROM went ORDER BY id",
        )
        .bind(viewer.workspace)
        .bind(saved.id)
        .bind(old.id)
        .bind(to.id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        super::deals::follow(tx, viewer.workspace, "deal", rows, frame).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn own(key: &str, kind: FieldType, more: impl FnOnce(&mut Field)) -> Field {
        let mut field = Field {
            id: Id::new_v4(),
            rev: Rev::from(1),
            of: CrmKind::Deal,
            key: key.into(),
            name: key.to_uppercase(),
            r#type: kind,
            options: None,
            position: 0.0,
            archived: false,
        };
        more(&mut field);
        field
    }
    fn options(keys: &[&str]) -> Option<Vec<FieldOption>> {
        let one = |k: &&str| FieldOption {
            key: Short::new(k).unwrap(),
            name: Short::new(k).unwrap(),
        };
        Some(keys.iter().map(one).collect())
    }
    fn patch(all: serde_json::Value) -> FieldPatch {
        serde_json::from_value(all).unwrap()
    }
    fn values(all: serde_json::Value) -> FieldValues {
        serde_json::from_value(all).unwrap()
    }

    #[test]
    fn a_value_fits_its_type_or_is_refused() {
        use FieldType::*;
        let member = "0198a000-0000-7000-8000-000000000001";
        for (kind, good, bad) in [
            (
                Text,
                vec![(json!("a"), json!("a"))],
                vec![json!(1), json!("a\0b")],
            ),
            (
                Number,
                vec![(json!(1.5), json!(1.5))],
                vec![json!("1.5"), json!(true)],
            ),
            (
                Money,
                vec![(json!(1250), json!(1250.0))],
                vec![json!(12.5), json!(1e15)],
            ),
            (
                Yesno,
                vec![(json!(false), json!(false))],
                vec![json!("yes"), json!(1)],
            ),
            (
                Date,
                vec![(json!("2026-01-02"), json!("2026-01-02"))],
                vec![json!("2026-1-2"), json!("29.12.2026"), json!("2026-02-30")],
            ),
            (
                Moment,
                vec![(
                    json!("2026-12-29T15:00:00+01:00"),
                    json!("2026-12-29T14:00:00Z"),
                )],
                vec![json!("2026-12-29"), json!("now")],
            ),
            (
                Choice,
                vec![(json!("a"), json!("a"))],
                vec![json!("c"), json!(["a"])],
            ),
            (
                Choices,
                vec![(json!(["b", "a", "b"]), json!(["b", "a"]))],
                vec![json!(["a", "c"]), json!("a")],
            ),
            (
                Mail,
                vec![(json!("ada@example.com"), json!("ada@example.com"))],
                vec![json!("ada"), json!("a b@example.com"), json!("a@b@c")],
            ),
            (
                Phone,
                vec![(json!("+49 30 1"), json!("+49 30 1"))],
                vec![json!(49)],
            ),
            (
                Link,
                vec![
                    (
                        json!("https://example.com/a"),
                        json!("https://example.com/a"),
                    ),
                    (json!("example.com:80/a"), json!("example.com:80/a")),
                ],
                vec![
                    json!("javascript:alert(1)"),
                    json!("file:///etc"),
                    json!("a b"),
                ],
            ),
            (
                Person,
                vec![(json!(member), json!(member))],
                vec![json!("Ada")],
            ),
        ] {
            let field = own("x", kind, |f| f.options = options(&["a", "b"]));
            let check = |v: &serde_json::Value| {
                check_fields(
                    std::slice::from_ref(&field),
                    &patch(json!({ "x": v })),
                    None,
                )
            };
            for (sent, kept) in good {
                let done = check(&sent).unwrap();
                assert_eq!(done.values, values(json!({ "x": kept })), "{kind:?} {sent}");
                assert_eq!(done.people.len(), usize::from(kind == Person));
            }
            for sent in bad {
                assert_eq!(check(&sent), Err(InvalidInput), "{kind:?} {sent}");
            }
        }
    }

    // The cases of `backend/common/tests/test_custom_fields.py` of Django-CRM (MIT, 79119dac).
    #[test]
    fn what_a_record_holds_stays_unless_somebody_changes_it() {
        let all = [
            own("size", FieldType::Choice, |f| {
                f.options = options(&["s", "m"])
            }),
            own("old", FieldType::Text, |f| f.archived = true),
            own("must", FieldType::Text, |_| {}),
        ];
        let held = values(json!({"size":"xl","old":"kept","must":"here"}));
        let check = |sent| check_fields(&all, &patch(sent), Some(&held)).unwrap();
        // Nothing sent, or everything sent back as it was: an option that is gone is no reason to refuse.
        for sent in [json!({}), json!({"size":"xl","old":"kept","must":"here"})] {
            let done = check(sent);
            assert_eq!(done.values, held);
        }
        // A field that is off cannot be written, and does not lose what it has.
        assert_eq!(check(json!({"old":"new"})).values, held);
        assert_eq!(check(json!({ "old": null })).values, held);
        // Empty means nothing there.
        for empty in [json!(null), json!(""), json!("  ")] {
            let done = check(json!({ "must": empty }));
            assert_eq!(done.values, values(json!({"size":"xl","old":"kept"})));
        }
        // A key that nobody has is left out and named.
        let done = check(json!({"nothing":"x","size":"m"}));
        assert_eq!(done.unknown, ["nothing"]);
        let new = json!({"size":"m","old":"kept","must":"here"});
        assert_eq!(done.values, values(new));
    }
}
