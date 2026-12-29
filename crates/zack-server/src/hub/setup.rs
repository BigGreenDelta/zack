//! What owners and admins decide about services, from their browser: connect, give, end, switch.
use super::{Known, Server, account, google, servers};
use crate::{App, auth::Caller, db, oauth};
use sqlx::Row;
use zack_core::{
    Tx,
    rights::{self, Give, Given},
};
use zack_proto::{ErrorCode, Id, Level, PassKind, PassObject, PassTo};

/// The workspace, held still while an owner or admin changes a service.
pub(crate) struct Change {
    tx: Tx<'static>,
    workspace: Id,
    me: Id,
    connection: Id,
}
impl Change {
    pub async fn begin(app: &App, caller: &Caller) -> Result<Self, ErrorCode> {
        let p = caller.principal;
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        oauth::lock_workspace(&mut tx, p.workspace).await?;
        // Read again under the lock. They may have lost the role a moment ago.
        let may: Option<bool> = sqlx::query_scalar(
            "SELECT role IN ('owner','admin') FROM actors WHERE workspace_id=$1 AND id=$2
               AND kind='human' AND enabled AND archived_at IS NULL",
        )
        .bind(p.workspace)
        .bind(p.actor)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
        if may != Some(true) {
            return Err(ErrorCode::Forbidden);
        }
        Ok(Self {
            tx,
            workspace: p.workspace,
            me: p.actor,
            connection: p.connection,
        })
    }
    async fn done(mut self, app: &App, op: &str, server: Id) -> Result<(), ErrorCode> {
        let (by, subject) = (Some(self.connection), [("service", server)]);
        let hint = oauth::record(&mut self.tx, self.workspace, self.me, by, op, &subject).await?;
        self.tx.commit().await.map_err(db)?;
        app.core.publish_hint(hint);
        Ok(())
    }
    /// The service is there from now on. Its tools are read next, and until then nobody sees it.
    pub async fn connect(
        mut self,
        app: &App,
        caller: &Caller,
        known: &Known,
        allowed: Option<&account::Allowed>,
    ) -> Result<Server, ErrorCode> {
        let id: Id = sqlx::query_scalar(
            "INSERT INTO hub_servers(workspace_id,slug,name,url,account,connected_by)
             VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(workspace_id,slug) DO UPDATE SET name=EXCLUDED.name,
               url=EXCLUDED.url,account=EXCLUDED.account,connected_by=EXCLUDED.connected_by,
               connected_at=clock_timestamp() RETURNING id",
        )
        .bind(self.workspace)
        .bind(known.slug)
        .bind(known.name)
        .bind(known.url)
        .bind(known.scopes.map_or("none", |_| "shared"))
        .bind(self.me)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db)?;
        if let Some(allowed) = allowed {
            account::keep(&mut self.tx, app, caller, id, allowed).await?;
        }
        let all = servers(&mut self.tx, self.workspace).await?;
        self.done(app, "service.connect", id).await?;
        all.into_iter()
            .find(|server| server.id == id)
            .ok_or(ErrorCode::Unavailable)
    }
    /// The app of the company at Google, for everybody here who signs in there.
    pub async fn google(
        mut self,
        app: &App,
        caller: &Caller,
        id: &str,
        secret: &str,
    ) -> Result<(), ErrorCode> {
        let server = google::set_client(&mut self.tx, app, caller, id, secret).await?;
        self.done(app, "service.connect", server).await
    }
    /// `decision` is what the person read before they pressed.
    pub async fn give(
        mut self,
        app: &App,
        server: Id,
        to: PassTo,
        level: Level,
        decision: &str,
    ) -> Result<(), ErrorCode> {
        let give = Give {
            object: object(server),
            scope: None,
            to,
            level,
            until: None,
            issue: None,
            parent: None,
            decision,
        };
        rights::give_pass(&mut self.tx, self.workspace, self.me, give).await?;
        self.done(app, "service.give", server).await
    }
    pub async fn switch(
        mut self,
        app: &App,
        server: Id,
        tool: &str,
        on: bool,
    ) -> Result<(), ErrorCode> {
        let changed = sqlx::query(
            "UPDATE hub_tools SET state=$4 WHERE workspace_id=$1 AND server_id=$2 AND name=$3 AND NOT gone",
        )
        .bind(self.workspace)
        .bind(server)
        .bind(tool)
        .bind(if on { "on" } else { "off" })
        .execute(&mut *self.tx)
        .await
        .map_err(db)?;
        if changed.rows_affected() == 0 {
            return Err(ErrorCode::NotFound);
        }
        self.done(app, "service.switch", server).await
    }
    /// Nobody can use it any more, and the sign-in is deleted here. What a person decided about each
    /// tool stays for the next time.
    pub async fn disconnect(mut self, app: &App, server: Id) -> Result<(), ErrorCode> {
        account::forget(&mut self.tx, self.workspace, server).await?;
        rights::end_passes(&mut self.tx, self.workspace, object(server)).await?;
        sqlx::query("UPDATE hub_servers SET listed_at=NULL WHERE workspace_id=$1 AND id=$2")
            .bind(self.workspace)
            .bind(server)
            .execute(&mut *self.tx)
            .await
            .map_err(db)?;
        self.done(app, "service.disconnect", server).await
    }
}
pub(crate) fn object(server: Id) -> PassObject {
    PassObject {
        kind: PassKind::Service,
        id: server,
    }
}

/// A tool as the page shows it.
pub(crate) struct Listed {
    pub name: String,
    pub about: String,
    pub read_only: bool,
    pub state: String,
}
/// Somebody who can get a pass.
pub(crate) struct Somebody {
    pub id: Id,
    pub name: String,
    pub human: bool,
    /// The person an agent works for.
    pub of: Option<String>,
}
/// Everything that the page of one service shows.
pub(crate) struct Shown {
    pub server: Server,
    /// Nobody signed in, or the service ended it.
    pub signed_out: bool,
    pub tools: Vec<Listed>,
    pub given: Vec<Given>,
    pub team: Vec<Somebody>,
}
/// Everybody here, `first` first.
pub(crate) async fn team(
    tx: &mut Tx<'_>,
    workspace: Id,
    first: Id,
) -> Result<Vec<Somebody>, ErrorCode> {
    let rows = sqlx::query(
        "SELECT a.id,a.name,a.kind='human' AS human,o.name AS of FROM actors a
         LEFT JOIN actors o ON o.workspace_id=a.workspace_id AND o.id=a.owner_id
         WHERE a.workspace_id=$1 AND a.enabled AND a.archived_at IS NULL
           AND (o.id IS NULL OR (o.enabled AND o.archived_at IS NULL))
         ORDER BY a.id<>$2,a.kind<>'human',lower(a.name),a.id LIMIT 200",
    )
    .bind(workspace)
    .bind(first)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let somebody = |row: &sqlx::postgres::PgRow| Somebody {
        id: row.get("id"),
        name: row.get("name"),
        human: row.get("human"),
        of: row.get("of"),
    };
    Ok(rows.iter().map(somebody).collect())
}
pub(crate) async fn show(
    app: &App,
    caller: &Caller,
    slug: &str,
) -> Result<Option<Shown>, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let all = servers(&mut tx, p.workspace).await?;
    let Some(server) = all.into_iter().find(|server| server.slug == slug) else {
        return Ok(None);
    };
    let signed_out = server.account
        && !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT FROM hub_accounts WHERE workspace_id=$1 AND server_id=$2 AND NOT refused)",
        )
        .bind(p.workspace)
        .bind(server.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
    let tools = sqlx::query(
        "SELECT name,about,read_only,state FROM hub_tools
         WHERE workspace_id=$1 AND server_id=$2 AND NOT gone ORDER BY name",
    )
    .bind(p.workspace)
    .bind(server.id)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let team = team(&mut tx, p.workspace, p.actor).await?;
    let given = rights::given(&mut tx, p.workspace, PassKind::Service, &[server.id]).await?;
    Ok(Some(Shown {
        server,
        signed_out,
        tools: tools
            .iter()
            .map(|row| Listed {
                name: row.get("name"),
                about: row.get("about"),
                read_only: row.get("read_only"),
                state: row.get("state"),
            })
            .collect(),
        given,
        team,
    }))
}
