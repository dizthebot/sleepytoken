use std::collections::HashMap;

use rusqlite::{Connection, params};

use super::*;

/// The Crush tables, with the columns sleepytoken reads, named and typed as Crush 1.2 creates
/// them.
const SCHEMA: &str = "
    CREATE TABLE sessions (id TEXT PRIMARY KEY, parent_session_id TEXT, title TEXT NOT NULL,
      updated_at INTEGER NOT NULL, created_at INTEGER NOT NULL);
    CREATE TABLE messages (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, role TEXT NOT NULL,
      parts TEXT NOT NULL default '[]', model TEXT, created_at INTEGER NOT NULL,
      updated_at INTEGER NOT NULL, finished_at INTEGER,
      is_summary_message INTEGER DEFAULT 0 NOT NULL);";

fn vars(set: &[(&str, String)]) -> impl Fn(&str) -> Option<String> + use<> {
    let set: HashMap<String, String> = set
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    move |key| set.get(key).cloned()
}

fn create(dir: &Path) -> Connection {
    std::fs::create_dir_all(dir).unwrap();
    let conn = Connection::open(dir.join("crush.db")).unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn
}

fn session(conn: &Connection, id: &str, parent: Option<&str>) {
    let now = Local::now().timestamp();
    conn.execute(
        "INSERT INTO sessions VALUES (?1, ?2, 'title', ?3, ?3)",
        params![id, parent, now - 3600],
    )
    .unwrap();
}

fn message(conn: &Connection, id: &str, session: &str, role: &str, parts: Value, summary: bool) {
    let now = Local::now().timestamp();
    conn.execute(
        "INSERT INTO messages VALUES (?1, ?2, ?3, ?4, 'm', ?5, ?5, NULL, ?6)",
        params![id, session, role, parts.to_string(), now - 3600, summary],
    )
    .unwrap();
}

fn text(t: &str) -> Value {
    serde_json::json!([{ "type": "text", "data": { "text": t } }])
}

fn list(data: &Path, projects: &[(&Path, &Path)]) {
    std::fs::create_dir_all(data).unwrap();
    let projects: Vec<Value> = projects
        .iter()
        .map(|(path, dir)| serde_json::json!({ "path": path, "data_dir": dir }))
        .collect();
    std::fs::write(
        data.join("projects.json"),
        serde_json::json!({ "projects": projects }).to_string(),
    )
    .unwrap();
}

#[test]
fn reads_what_the_user_asked_crush() {
    let root = tempfile::tempdir().unwrap();
    let conn = create(root.path());
    session(&conn, "mine", None);
    session(&conn, "title-mine", Some("mine"));
    session(&conn, "task", Some("mine"));
    let ask = serde_json::json!([
        { "type": "text", "data": { "text": "add an export to csv", "context": "host notes" } },
        { "type": "binary", "data": { "Path": "a.png" } }
    ]);
    message(&conn, "1", "mine", "user", ask, false);
    let reply = serde_json::json!([
        { "type": "reasoning", "data": { "thinking": "hm" } },
        { "type": "tool_call", "data": { "name": "bash" } },
        { "type": "text", "data": { "text": "the export works now" } }
    ]);
    message(&conn, "2", "mine", "assistant", reply, false);
    message(
        &conn,
        "3",
        "mine",
        "assistant",
        text("a summary of it all"),
        true,
    );
    let hidden = serde_json::json!([{ "type": "text", "data": { "text": "keep going with the plan", "hidden": true } }]);
    message(&conn, "4", "mine", "user", hidden, false);
    let resumed = "The previous session was interrupted because it got too long, the initial \
                   user request was: `add an export to csv`";
    message(&conn, "5", "mine", "user", text(resumed), false);
    message(
        &conn,
        "6",
        "mine",
        "user",
        text("Your last reply wrote a tool call as plain text, so nothing ran."),
        false,
    );
    message(
        &conn,
        "7",
        "mine",
        "tool",
        text("output of a tool run"),
        false,
    );
    message(
        &conn,
        "8",
        "title-mine",
        "user",
        text("name this chat for the list"),
        false,
    );
    message(
        &conn,
        "9",
        "task",
        "user",
        text("search the whole repository"),
        false,
    );
    message(
        &conn,
        "10",
        "mine",
        "user",
        Value::String("not parts".into()),
        false,
    );
    conn.execute(
        "INSERT INTO messages VALUES ('11', 'mine', 'user', '{', 'm', ?1, ?1, NULL, 0)",
        [Local::now().timestamp() - 3600],
    )
    .unwrap();

    let found = read(&root.path().join("crush.db"), Some(root.path()), 7).unwrap();
    assert_eq!(found.len(), 1);
    let s = &found[0].1;
    assert_eq!(s.users, ["add an export to csv"]);
    assert_eq!(s.last_assistant.as_deref(), Some("the export works now"));
    assert_eq!(s.cwd.as_deref(), Some(root.path()));
}

#[test]
fn skips_old_messages_and_sleepytokens_own_runs() {
    let root = tempfile::tempdir().unwrap();
    let night = root.path().join("nights").join("task");
    let repo = root.path().join("app");
    for (dir, ask) in [
        (&night, "work through the task"),
        (&repo, "add dark mode to the app"),
    ] {
        let conn = create(&dir.join(".crush"));
        session(&conn, "s", None);
        message(&conn, "1", "s", "user", text(ask), false);
        conn.execute(
            "INSERT INTO messages VALUES ('old', 's', 'user', ?1, 'm', 1000, 1000, NULL, 0)",
            [text("an old idea").to_string()],
        )
        .unwrap();
    }
    let data = root.path().join("data");
    list(
        &data,
        &[
            (&night, &night.join(".crush")),
            (&repo, &repo.join(".crush")),
        ],
    );
    let dbs = databases(
        &vars(&[("CRUSH_GLOBAL_DATA", data.display().to_string())]),
        root.path(),
    );
    let (found, files, problems) = items("crush", dbs, 7, &root.path().join("nights"));
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(files, 1);
    let texts: Vec<&str> = found.iter().map(|i| i.text.as_str()).collect();
    assert_eq!(texts, ["add dark mode to the app"]);
    assert_eq!(found[0].source, "crush session");
}

#[test]
fn finds_the_databases_projects_json_lists() {
    let root = tempfile::tempdir().unwrap();
    let app = root.path().join("app");
    let sub = app.join("sub");
    let shared = root.path().join("shared");
    let gone = root.path().join("gone");
    create(&app.join(".crush"));
    create(&shared);
    let data = data_dir(&vars(&[]), root.path());
    list(
        &data,
        &[
            (&sub, &app.join(".crush")),
            (&app, &app.join(".crush")),
            (&app, &shared),
            (&sub, &shared),
            (&gone, &gone.join(".crush")),
        ],
    );
    // A `.crush` found from a subfolder ran in the folder that holds it; a database projects
    // share elsewhere has no folder to name.
    assert_eq!(
        databases(&vars(&[]), root.path()).unwrap(),
        [
            (app.join(".crush").join("crush.db"), Some(app.clone())),
            (shared.join("crush.db"), None),
        ]
    );
}

/// A project pointed at another's data folder is not below it, so neither folder is the one.
#[test]
fn a_database_unrelated_projects_share_has_no_folder() {
    let root = tempfile::tempdir().unwrap();
    let app = root.path().join("app");
    let other = root.path().join("other");
    create(&app.join(".crush"));
    let data = data_dir(&vars(&[]), root.path());
    list(
        &data,
        &[(&app, &app.join(".crush")), (&other, &app.join(".crush"))],
    );
    assert_eq!(
        databases(&vars(&[]), root.path()).unwrap(),
        [(app.join(".crush").join("crush.db"), None)]
    );
}

#[test]
fn a_database_shared_under_two_spellings_has_no_folder() {
    let root = tempfile::tempdir().unwrap();
    let app = root.path().join("app");
    let other = root.path().join("other");
    create(&app.join(".crush"));
    std::fs::create_dir_all(&other).unwrap();
    let data = data_dir(&vars(&[]), root.path());
    let respelled = other.join("..").join("app").join(".crush");
    list(&data, &[(&app, &app.join(".crush")), (&other, &respelled)]);
    assert_eq!(
        databases(&vars(&[]), root.path()).unwrap(),
        [(app.join(".crush").join("crush.db"), None)]
    );
}

#[test]
fn a_projects_json_that_cannot_be_read_is_reported() {
    let root = tempfile::tempdir().unwrap();
    let data = data_dir(&vars(&[]), root.path());
    let read = || {
        let dbs = databases(&vars(&[]), root.path());
        items("crush", dbs, 7, root.path()).2
    };
    assert_eq!(read(), Vec::<String>::new());
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("projects.json"), "{").unwrap();
    let problems = read();
    assert!(
        problems.len() == 1 && problems[0].contains("projects.json"),
        "{problems:?}"
    );
}

/// Crush keeps whole seconds, so two sessions can hold the same words at the same time.
#[test]
fn the_same_request_in_two_sessions_is_read_twice() {
    let root = tempfile::tempdir().unwrap();
    let conn = create(root.path());
    for id in ["a", "b"] {
        session(&conn, id, None);
    }
    let now = Local::now().timestamp() - 3600;
    for (id, s) in [("1", "a"), ("2", "b")] {
        conn.execute(
            "INSERT INTO messages VALUES (?1, ?2, 'user', ?3, 'm', ?4, ?4, NULL, 0)",
            params![id, s, text("add an export to csv").to_string(), now],
        )
        .unwrap();
    }
    let found = read(&root.path().join("crush.db"), None, 7).unwrap();
    assert_eq!(found.len(), 2);
}

/// The row budget drops what the query returns last: the oldest messages, not those of the
/// sessions started first.
#[test]
fn the_newest_messages_come_first_whatever_their_session_started() {
    let root = tempfile::tempdir().unwrap();
    let conn = create(root.path());
    let now = Local::now().timestamp();
    for (id, started) in [("old", now - 9000), ("new", now - 5000)] {
        conn.execute(
            "INSERT INTO sessions VALUES (?1, NULL, 'title', ?2, ?2)",
            params![id, started],
        )
        .unwrap();
    }
    for (id, s, at) in [("1", "new", now - 4000), ("2", "old", now - 10)] {
        conn.execute(
            "INSERT INTO messages VALUES (?1, ?2, 'user', ?3, 'm', ?4, ?4, NULL, 0)",
            params![id, s, text(s).to_string(), at],
        )
        .unwrap();
    }
    let turns = query(&root.path().join("crush.db"), 0).unwrap();
    // `rows` turns the query's newest-first answer around.
    let order: Vec<&str> = turns.iter().map(|t| t.session.as_str()).collect();
    assert_eq!(order, ["new", "old"]);
}

#[test]
fn crush_data_folder_follows_its_variables() {
    let home = Path::new("/home/me");
    let plain = if cfg!(windows) {
        home.join("AppData").join("Local").join("crush")
    } else {
        home.join(".local").join("share").join("crush")
    };
    assert_eq!(data_dir(&vars(&[]), home), plain);
    assert_eq!(
        data_dir(&vars(&[("XDG_DATA_HOME", " ".into())]), home),
        plain
    );
    assert_eq!(
        data_dir(&vars(&[("XDG_DATA_HOME", "/data".into())]), home),
        Path::new("/data").join("crush")
    );
    assert_eq!(
        data_dir(
            &vars(&[
                ("XDG_DATA_HOME", "/data".into()),
                ("CRUSH_GLOBAL_DATA", "/mine".into())
            ]),
            home
        ),
        Path::new("/mine")
    );
}

/// Crush has no session folders, so it is read unless it is skipped.
#[test]
fn crush_sessions_are_read_without_session_folders() {
    let agent = crate::agents::all(&crate::config::Config::default())
        .into_iter()
        .find(|a| a.name == "crush")
        .unwrap();
    assert!(crate::sources::reads_sessions(
        &crate::config::Config::default(),
        &agent
    ));
    let skipped: crate::config::Config = toml::from_str("[sources]\nskip = [\"crush\"]\n").unwrap();
    assert!(!crate::sources::reads_sessions(&skipped, &agent));
}
