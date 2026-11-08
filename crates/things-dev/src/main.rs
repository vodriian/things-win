//! Developer CLI for checking the sync and list logic against a real account.
//! Read-only: nothing here can write to Things Cloud.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use chrono::Local;
use things_cloud::Client;
use things_core::{
    Replica, Snapshot, ViewId, dates,
    model::{Repeat, StartList, Status, TaskKind},
    paths, secrets,
    sync::{self, Credentials},
    views,
};

const USAGE: &str = "\
things-dev: read-only tools for the Things Cloud replica

USAGE:
  things-dev login [EMAIL]          check credentials and save them to Credential Manager
  things-dev logout                 remove saved credentials
  things-dev sync                   download new history into the dev replica
  things-dev stats                  counts, cursor and data-quality checks
  things-dev view NAME [--all]      print a list: inbox today upcoming anytime someday logbook trash
  things-dev projects               list areas and open projects
  things-dev project TEXT           print the first project whose title contains TEXT
  things-dev refold                 rebuild state from the local log and report problems
  things-dev export-log FILE        write the raw history as JSON lines (personal data!)

OPTIONS:
  --db PATH   replica to use (default: %LOCALAPPDATA%\\ThingsWin\\dev-replica.db)
";

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let db: PathBuf = match take_option(&mut args, "--db")? {
        Some(path) => PathBuf::from(path),
        None => paths::data_dir()?.join("dev-replica.db"),
    };
    let all = take_flag(&mut args, "--all");

    let Some(cmd) = args.first().cloned() else {
        print!("{USAGE}");
        return Ok(());
    };
    match cmd.as_str() {
        "login" => login(args.get(1).cloned()).await,
        "logout" => {
            secrets::delete()?;
            println!("Removed saved credentials.");
            Ok(())
        }
        "sync" => sync_cmd(&db).await,
        "stats" => stats(&db),
        "view" => {
            let name = args.get(1).context("view needs a list name")?;
            let id = ViewId::parse(name).with_context(|| format!("unknown list {name:?}"))?;
            print_view(&snapshot(&db)?, &id, all);
            Ok(())
        }
        "projects" => projects(&snapshot(&db)?),
        "project" => {
            let needle = args.get(1).context("project needs part of a title")?.to_lowercase();
            let snap = snapshot(&db)?;
            let project = snap
                .tasks
                .values()
                .filter(|t| t.kind == TaskKind::Project && !t.trashed)
                .find(|t| t.title.to_lowercase().contains(&needle))
                .with_context(|| format!("no project matching {needle:?}"))?;
            print_view(&snap, &ViewId::Project(project.id.clone()), all);
            Ok(())
        }
        "refold" => {
            let mut replica = Replica::open(&db)?;
            let report = replica.refold()?;
            println!("Rebuilt {} objects from {} log items.", replica.state().len(), replica.log_len()?);
            println!("Unparseable objects: {}", report.item_errors.len());
            for e in report.item_errors.iter().take(20) {
                println!("  {:?}: {}", e.id, e.reason);
            }
            println!("Note deltas that failed to apply: {}", report.note_errors);
            Ok(())
        }
        "export-log" => {
            let path = args.get(1).context("export-log needs a file path")?;
            let replica = Replica::open(&db)?;
            let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
            let n = replica.export_log(&mut file)?;
            println!("Wrote {n} items to {path}. This is personal data: keep it out of git.");
            Ok(())
        }
        "help" | "--help" | "-h" => {
            print!("{USAGE}");
            Ok(())
        }
        other => bail!("unknown command {other:?}\n\n{USAGE}"),
    }
}

fn take_option(args: &mut Vec<String>, name: &str) -> Result<Option<String>> {
    let Some(pos) = args.iter().position(|a| a == name) else {
        return Ok(None);
    };
    if pos + 1 >= args.len() {
        bail!("{name} needs a value");
    }
    let value = args.remove(pos + 1);
    args.remove(pos);
    Ok(Some(value))
}

fn take_flag(args: &mut Vec<String>, name: &str) -> bool {
    let before = args.len();
    args.retain(|a| a != name);
    args.len() != before
}

fn client() -> Result<Client> {
    Ok(Client::new(paths::instance_id()?)?)
}

async fn login(email: Option<String>) -> Result<()> {
    let email = match email {
        Some(e) => e,
        None => {
            eprint!("Things Cloud email: ");
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            line.trim().to_owned()
        }
    };
    let password = rpassword::prompt_password("Password: ")?;
    let key = client()?.login(&email, &password).await?;
    secrets::save(&Credentials { email: email.clone(), password: Some(password), history_key: Some(key) })?;
    println!("Logged in as {email}. Credentials saved to Windows Credential Manager (ThingsWin).");
    Ok(())
}

async fn sync_cmd(db: &Path) -> Result<()> {
    let mut creds = secrets::load()?.context("not logged in: run `things-dev login` first")?;
    let mut replica = Replica::open(db)?;
    replica.set_account(&creds.email)?;
    let client = client()?;
    let key = match creds.history_key.clone() {
        Some(k) => k,
        None => {
            let password = creds.password.clone().context("no saved password: log in again")?;
            let key = client.login(&creds.email, &password).await?;
            creds.history_key = Some(key.clone());
            secrets::save(&creds)?;
            key
        }
    };
    let start = replica.cursor().next_start_index;
    eprintln!("Syncing from item {start}...");
    let mut last_print = 0;
    let outcome = sync::pull(&client, &key, &mut replica, |n| {
        if n - last_print >= 1000 {
            last_print = n;
            eprintln!("  {n} items");
        }
    })
    .await?;
    println!(
        "Fetched {} items in {} pages{}. Objects: {}. Unparseable: {}. Bad note deltas: {}.",
        outcome.items,
        outcome.pages,
        if outcome.truncated { " (stopped at a safety cap; run again)" } else { "" },
        replica.state().len(),
        outcome.report.item_errors.len(),
        outcome.report.note_errors,
    );
    Ok(())
}

fn snapshot(db: &Path) -> Result<Snapshot> {
    let replica = Replica::open(db)?;
    if replica.state().is_empty() {
        bail!("the replica at {} is empty: run `things-dev sync` first", db.display());
    }
    Ok(Snapshot::from_state(replica.state()))
}

fn stats(db: &Path) -> Result<()> {
    let replica = Replica::open(db)?;
    let snap = Snapshot::from_state(replica.state());
    let cursor = replica.cursor();
    println!("Replica: {}", db.display());
    println!("Account: {}", replica.account()?.unwrap_or_else(|| "-".into()));
    println!("Log items: {}   next start: {}   head: {:?}", replica.log_len()?, cursor.next_start_index, cursor.head_index);

    let mut entities: BTreeMap<&str, usize> = BTreeMap::new();
    for obj in replica.state().values() {
        *entities.entry(obj.entity.as_str()).or_default() += 1;
    }
    println!("\nObjects by entity:");
    for (e, n) in &entities {
        println!("  {:<16} {n}", if e.is_empty() { "(none)" } else { e });
    }

    let count = |f: &dyn Fn(&things_core::Task) -> bool| snap.tasks.values().filter(|t| f(t)).count();
    println!("\nTasks: {}", snap.tasks.len());
    println!("  to-dos {}  projects {}  headings {}", count(&|t| t.kind == TaskKind::Todo), count(&|t| t.kind == TaskKind::Project), count(&|t| t.kind == TaskKind::Heading));
    println!("  open {}  completed {}  canceled {}  trashed {}", count(&|t| t.status == Status::Open), count(&|t| t.status == Status::Completed), count(&|t| t.status == Status::Canceled), count(&|t| t.trashed));
    println!("  repeat templates {}  repeat instances {}", count(&|t| t.repeat == Repeat::Template), count(&|t| t.repeat == Repeat::Instance));
    println!("  with reminders {}", count(&|t| t.reminder_offset.is_some()));
    println!("Areas: {}   Tags: {}", snap.areas.len(), snap.tags.len());
    println!("Dangling references (project/heading/area that doesn't exist): {}", snap.dangling_refs);

    let today = dates::local_today();
    let c = views::counts(&snap, today);
    println!("\nBadges for {today}: Inbox {}  Today {} (deadline due {})", c.inbox, c.today, c.today_due);
    for id in ViewId::fixed() {
        let vm = views::view(&snap, &id, today);
        println!("  {:<10} {}", vm.title, vm.row_count());
    }
    Ok(())
}

fn projects(snap: &Snapshot) -> Result<()> {
    let print_projects = |area: Option<things_core::Id>, indent: &str| {
        for p in snap.projects_by_area.get(&area).into_iter().flatten() {
            let t = &snap.tasks[p];
            let progress = snap.project_progress.get(p).copied().unwrap_or_default();
            let someday = if t.start == StartList::Someday { "  (someday)" } else { "" };
            println!("{indent}◔ {}  {}/{}{someday}", t.title, progress.done, progress.total);
        }
    };
    print_projects(None, "");
    for area in &snap.area_order {
        println!("▣ {}", snap.areas[area].title);
        print_projects(Some(area.clone()), "    ");
    }
    Ok(())
}

fn print_view(snap: &Snapshot, id: &ViewId, all: bool) {
    let today = dates::local_today();
    let vm = views::view(snap, id, today);
    println!("{} ({})", vm.title, vm.row_count());
    let limit = if all { usize::MAX } else { 40 };
    for section in &vm.sections {
        let title = match &section.title {
            Some(t) if !t.is_empty() => Some(t.clone()),
            _ => match &section.kind {
                views::SectionKind::Projects => Some("Projects".into()),
                _ => None,
            },
        };
        if let Some(t) = title {
            println!("\n  {t}");
        }
        for (i, row) in section.rows.iter().enumerate() {
            if i == limit {
                println!("    … {} more (use --all)", section.rows.len() - limit);
                break;
            }
            println!("    {}", describe(snap, row, today));
        }
    }
}

fn describe(snap: &Snapshot, id: &str, today: chrono::NaiveDate) -> String {
    let Some(t) = snap.task(id) else { return format!("? {id}") };
    let mark = match (t.kind, t.status) {
        (TaskKind::Project, _) => "◔",
        (_, Status::Completed) => "✓",
        (_, Status::Canceled) => "✕",
        _ => "○",
    };
    let mut out = format!("{mark} {}", if t.title.is_empty() { "(untitled)" } else { &t.title });
    if let Some(container) = snap.container_title(t) {
        out.push_str(&format!("  — {container}"));
    }
    let tags = snap.tag_titles(&t.tags);
    if !tags.is_empty() {
        out.push_str(&format!("  [{}]", tags.join(", ")));
    }
    if let Some(d) = t.scheduled
        && d != today
    {
        out.push_str(&format!("  ⧗ {d}"));
    }
    if let Some(d) = t.deadline {
        out.push_str(&format!("  ⚑ {d}"));
    }
    if let Some((done, total)) = t.checklist_progress() {
        out.push_str(&format!("  ☑ {done}/{total}"));
    }
    if t.notes.is_some() {
        out.push_str("  ✎");
    }
    if t.repeat != Repeat::None {
        out.push_str("  ↻");
    }
    if let Some(at) = things_core::reminders::reminder_time(t) {
        out.push_str(&format!("  ⏰ {}", at.with_timezone(&Local).format("%Y-%m-%d %H:%M")));
    }
    if let Some(sp) = t.stopped
        && t.status.is_closed()
    {
        out.push_str(&format!("  ({})", sp.with_timezone(&Local).format("%Y-%m-%d")));
    }
    out
}
