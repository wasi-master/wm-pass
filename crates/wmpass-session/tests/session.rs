//! The contract the shells rely on: secrets stay behind the handle unless asked for.
// The helpers below are not `#[test]` functions, so clippy's test exemption misses them.
#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use wmpass_session::{Call, Reply, Service};

const FAST: &str = r#""kdf":{"m_kib":65536,"t":3,"p":1}"#;
const PASSWORD_MARKER: &str = "PasswordMarker-5f3a";
const NOTE_MARKER: &str = "NoteMarker-77a1";
const CUSTOM_MARKER: &str = "CustomMarker-02bc";

fn call(s: &mut Service, method: &str, handle: u64, args: Value) -> Reply {
    let args = args.to_string();
    s.call(method, Call { handle, args: &args, now_ms: 1_700_000_000_000, ..Call::default() })
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn secret_call(s: &mut Service, method: &str, handle: u64, args: Value, secret: &[u8]) -> Reply {
    let args = args.to_string();
    s.call(method, Call { handle, args: &args, secret, now_ms: 1_700_000_000_000, ..Call::default() })
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn json_of(reply: &Reply) -> Value {
    serde_json::from_str(&reply.json).unwrap()
}

fn new_vault(s: &mut Service) -> u64 {
    let args = format!(r#"{{"name":"Test",{FAST}}}"#);
    let reply = s
        .call("vault.create", Call { args: &args, secret: b"master", now_ms: 1000, ..Call::default() })
        .unwrap();
    json_of(&reply)["handle"].as_u64().unwrap()
}

fn login(s: &mut Service, handle: u64) -> String {
    let reply = call(s, "entry.create", handle, json!({
        "kind": "login",
        "title": "Mail",
        "fields": {"username": "me@example.com"},
        "sites": [{"Domain": "example.com"}],
    }));
    let id = json_of(&reply)["id"].as_str().unwrap().to_owned();
    secret_call(s, "entry.set_secret", handle, json!({"id": id, "field": "password"}), PASSWORD_MARKER.as_bytes());
    secret_call(s, "entry.set_secret", handle, json!({"id": id, "field": "notes"}), NOTE_MARKER.as_bytes());
    secret_call(s, "entry.custom_set", handle, json!({"id": id, "name": "PIN", "kind": "hidden"}), CUSTOM_MARKER.as_bytes());
    id
}

#[test]
fn no_view_carries_a_secret() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    let mut seen = String::new();
    for (method, args) in [
        ("entry.list", json!({"query": ""})),
        ("entry.get", json!({"id": id})),
        ("vault.info", json!({})),
        ("match.web", json!({"url": "https://example.com/login"})),
        ("health.report", json!({})),
        ("folder.list", json!({})),
        ("slot.list", json!({})),
        ("linked.list", json!({})),
    ] {
        seen.push_str(&call(&mut s, method, h, args).json);
    }
    for marker in [PASSWORD_MARKER, NOTE_MARKER, CUSTOM_MARKER] {
        assert!(!seen.contains(marker), "{marker} crossed in a view");
    }
    assert!(seen.contains("me@example.com"));
    assert!(seen.contains("\"has_password\":true"));
}

#[test]
fn a_secret_comes_out_only_when_asked_for_and_only_as_bytes() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    let reply = call(&mut s, "entry.reveal", h, json!({"id": id, "field": "password"}));
    assert_eq!(reply.secret.as_deref().map(Vec::as_slice), Some(PASSWORD_MARKER.as_bytes()));
    assert_eq!(reply.json, "{}");
    let reply = call(&mut s, "entry.reveal", h, json!({"id": id, "field": "notes"}));
    assert_eq!(reply.secret.as_deref().map(Vec::as_slice), Some(NOTE_MARKER.as_bytes()));
    let err = s.call("entry.reveal", Call { handle: h, args: &json!({"id": id, "field": "username"}).to_string(), ..Call::default() });
    assert!(err.is_err(), "a plain field is not revealed through the secret path");
}

#[test]
fn secret_fields_refuse_values_in_json() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    let args = json!({"id": id, "fields": {"password": "in-json"}}).to_string();
    let err = s.call("entry.set", Call { handle: h, args: &args, ..Call::default() }).unwrap_err();
    assert_eq!(err.code, "invalid");
}

#[test]
fn changing_a_secret_keeps_the_old_value_and_a_repeat_adds_nothing() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    secret_call(&mut s, "entry.set_secret", h, json!({"id": id, "field": "password"}), b"second");
    secret_call(&mut s, "entry.set_secret", h, json!({"id": id, "field": "password"}), b"second");
    let detail = json_of(&call(&mut s, "entry.get", h, json!({"id": id})));
    let history = detail["history"].as_array().unwrap();
    assert_eq!(history.len(), 1);
    let old = call(&mut s, "entry.reveal_history", h, json!({"id": id, "index": 0}));
    assert_eq!(old.secret.as_deref().map(Vec::as_slice), Some(PASSWORD_MARKER.as_bytes()));
}

#[test]
fn locking_makes_a_handle_useless() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    login(&mut s, h);
    call(&mut s, "vault.lock", h, json!({}));
    let err = s.call("entry.list", Call { handle: h, ..Call::default() }).unwrap_err();
    assert_eq!(err.code, "locked");
    let h = new_vault(&mut s);
    s.lock_all();
    assert_eq!(s.call("entry.list", Call { handle: h, ..Call::default() }).unwrap_err().code, "locked");
}

#[test]
fn save_reopen_and_quick_unlock() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    let saved = call(&mut s, "vault.save", h, json!({}));
    let file = saved.blobs[0].clone();
    for marker in [PASSWORD_MARKER, NOTE_MARKER, CUSTOM_MARKER, "Mail"] {
        assert!(!file.windows(marker.len()).any(|w| w == marker.as_bytes()));
    }
    let key = call(&mut s, "vault.key_for_wrapping", h, json!({})).secret.unwrap();
    s.lock_all();

    let blobs: [&[u8]; 1] = [&file];
    let wrong = s.call("vault.open", Call { secret: b"nope", blobs: &blobs, ..Call::default() }).unwrap();
    assert_eq!(json_of(&wrong)["outcome"], "no_match");
    let open = s.call("vault.open", Call { secret: b"master", blobs: &blobs, ..Call::default() }).unwrap();
    assert_eq!(json_of(&open)["outcome"], "opened");
    s.lock_all();

    let open = s.call("vault.open_key", Call { secret: &key, blobs: &blobs, ..Call::default() }).unwrap();
    let h = json_of(&open)["handle"].as_u64().unwrap();
    let got = call(&mut s, "entry.reveal", h, json!({"id": id, "field": "password"}));
    assert_eq!(got.secret.as_deref().map(Vec::as_slice), Some(PASSWORD_MARKER.as_bytes()));
}

/// A browser's quick unlock: the key is sealed under a passkey's answer and comes back only
/// with that same answer. The page never holds the key itself.
#[test]
fn a_passkey_answer_seals_and_reopens_the_key() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    let file = call(&mut s, "vault.save", h, json!({})).blobs[0].clone();
    let answer = [7u8; 32];
    let sealed = secret_call(&mut s, "vault.quick_seal", h, json!({}), &answer);
    assert!(sealed.secret.is_none(), "the key does not come out");
    let sealed = sealed.blobs[0].clone();
    s.lock_all();

    let blobs: [&[u8]; 2] = [&sealed, &file];
    let wrong = s.call("vault.quick_open", Call { secret: &[8u8; 32], blobs: &blobs, ..Call::default() });
    assert_eq!(wrong.err().map(|e| e.code), Some("wrong_password"));
    let open = s.call("vault.quick_open", Call { secret: &answer, blobs: &blobs, ..Call::default() }).unwrap();
    let h = json_of(&open)["handle"].as_u64().unwrap();
    let got = call(&mut s, "entry.reveal", h, json!({"id": id, "field": "password"}));
    assert_eq!(got.secret.as_deref().map(Vec::as_slice), Some(PASSWORD_MARKER.as_bytes()));
}

#[test]
fn the_shelf_stays_shut_to_a_held_id_until_a_fresh_unlock() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    call(&mut s, "entry.common", h, json!({"id": id, "hidden": true}));
    let args = json!({"id": id, "field": "password"}).to_string();
    let err = s.call("entry.reveal", Call { handle: h, args: &args, ..Call::default() }).unwrap_err();
    assert_eq!(err.code, "shelf_closed");
    let rows = json_of(&call(&mut s, "entry.list", h, json!({"query": "hidden"})));
    assert_eq!(rows.as_array().unwrap().len(), 0);
    let matched = json_of(&call(&mut s, "match.web", h, json!({"url": "https://example.com"})));
    assert_eq!(matched.as_array().unwrap().len(), 0);

    let wrong = s.call("shelf.open", Call { handle: h, secret: b"nope", ..Call::default() }).unwrap_err();
    assert_eq!(wrong.code, "wrong_password");
    secret_call(&mut s, "shelf.open", h, json!({}), b"master");
    let rows = json_of(&call(&mut s, "entry.list", h, json!({"query": "hidden"})));
    assert_eq!(rows.as_array().unwrap().len(), 1);
    call(&mut s, "shelf.close", h, json!({}));
    assert!(s.call("entry.get", Call { handle: h, args: &json!({"id": id}).to_string(), ..Call::default() }).is_err());
}

#[test]
fn every_kind_can_be_filled_in_from_its_own_table() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let kinds = json_of(&call(&mut s, "kinds", 0, json!({})));
    for row in kinds.as_array().unwrap() {
        let kind = row["kind"].as_str().unwrap();
        let id = json_of(&call(&mut s, "entry.create", h, json!({"kind": kind, "title": kind})))["id"]
            .as_str()
            .unwrap()
            .to_owned();
        for field in row["fields"].as_array().unwrap() {
            let key = field["key"].as_str().unwrap();
            if field["secret"].as_bool().unwrap() {
                secret_call(&mut s, "entry.set_secret", h, json!({"id": id, "field": key}), b"value");
                let got = call(&mut s, "entry.reveal", h, json!({"id": id, "field": key}));
                assert_eq!(got.secret.as_deref().map(Vec::as_slice), Some(&b"value"[..]), "{kind}.{key}");
            } else {
                let value = match field["input"].as_str().unwrap() {
                    "toggle" => json!(true),
                    "number" | "date" => json!(443),
                    "choice" => field["choices"][0].clone(),
                    _ => json!("value"),
                };
                call(&mut s, "entry.set", h, json!({"id": id, "fields": {key: value}}));
            }
        }
        let detail = json_of(&call(&mut s, "entry.get", h, json!({"id": id})));
        for field in detail["fields"].as_array().unwrap() {
            assert_eq!(field["has_value"], true, "{kind}.{}", field["key"]);
            if field["secret"] == true {
                assert!(field["value"].is_null());
            }
        }
    }
}

#[test]
fn trash_undo_and_purge() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    call(&mut s, "entry.trash", h, json!({"id": id}));
    assert_eq!(json_of(&call(&mut s, "entry.list", h, json!({}))).as_array().unwrap().len(), 0);
    let trash = json_of(&call(&mut s, "entry.list", h, json!({"query": "trashed"})));
    assert_eq!(trash[0]["trashed"], true);
    call(&mut s, "entry.restore", h, json!({"id": id}));
    assert_eq!(json_of(&call(&mut s, "entry.list", h, json!({}))).as_array().unwrap().len(), 1);
    call(&mut s, "entry.purge", h, json!({"id": id}));
    assert!(s.call("entry.get", Call { handle: h, args: &json!({"id": id}).to_string(), ..Call::default() }).is_err());
}

#[test]
fn otp_seed_never_shows_and_codes_do() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    let seed = "JBSWY3DPEHPK3PXP";
    secret_call(&mut s, "entry.otp_set", h, json!({"id": id, "issuer": "Mail"}), seed.as_bytes());
    let detail = call(&mut s, "entry.get", h, json!({"id": id}));
    assert!(!detail.json.contains(seed));
    let codes = call(&mut s, "otp.codes", h, json!({}));
    assert!(!codes.json.contains(seed));
    let codes = json_of(&codes);
    assert_eq!(codes[0]["code"].as_str().unwrap().len(), 6);
    let args = json!({"id": id}).to_string();
    let err = s.call("entry.otp_set", Call { handle: h, args: &args, secret: b"not base32!!", ..Call::default() });
    assert!(err.is_err(), "a mistyped seed fails when it is entered");
}

#[test]
fn import_previews_before_it_changes_anything() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let csv = b"name,url,username,password\nSite,https://site.example,me,p4ss\n";
    let blobs: [&[u8]; 1] = [csv];
    let first = s.call("import.detect", Call { blobs: &blobs, ..Call::default() }).unwrap();
    let name = json_of(&first)["format"].as_str().unwrap().to_owned();
    let args2 = json!({"format": name}).to_string();
    let preview = s.call("import.read", Call { handle: h, args: &args2, blobs: &blobs, now_ms: 2000, ..Call::default() }).unwrap();
    assert_eq!(json_of(&preview)["count"], 1);
    assert!(!preview.json.contains("p4ss"));
    assert_eq!(json_of(&call(&mut s, "entry.list", h, json!({}))).as_array().unwrap().len(), 0);
    let done = call(&mut s, "import.apply", h, json!({}));
    assert_eq!(json_of(&done)["added"], 1);
    assert_eq!(json_of(&call(&mut s, "entry.list", h, json!({}))).as_array().unwrap().len(), 1);
}

#[test]
fn duress_password_reports_without_opening() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    secret_call(&mut s, "slot.add", h, json!({"label": "Panic", "action": "wipe"}), b"panic");
    let file = call(&mut s, "vault.save", h, json!({})).blobs[0].clone();
    s.lock_all();
    let blobs: [&[u8]; 1] = [&file];
    let reply = s.call("vault.open", Call { secret: b"panic", blobs: &blobs, ..Call::default() }).unwrap();
    let reply = json_of(&reply);
    assert_eq!(reply["outcome"], "duress");
    assert_eq!(reply["action"], "wipe");
    assert!(s.open_handles().is_empty());
}

#[test]
fn key_file_slot_asks_for_its_factor() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let args = json!({"label": "Key file", "factor": {"kind": "key_file"}}).to_string();
    let contents: [&[u8]; 1] = [b"key file contents"];
    s.call("slot.add", Call { handle: h, args: &args, secret: b"second", blobs: &contents, now_ms: 5 }).unwrap();
    let file = call(&mut s, "vault.save", h, json!({})).blobs[0].clone();
    s.lock_all();
    let only: [&[u8]; 1] = [&file];
    let reply = json_of(&s.call("vault.open", Call { secret: b"second", blobs: &only, ..Call::default() }).unwrap());
    assert_eq!(reply["outcome"], "needs_factor");
    assert_eq!(reply["factors"][0]["kind"], "key_file");
    let both: [&[u8]; 2] = [b"key file contents", &file];
    let args = json!({"factors": ["key_file"]}).to_string();
    let reply = json_of(&s.call("vault.open", Call { args: &args, secret: b"second", blobs: &both, ..Call::default() }).unwrap());
    assert_eq!(reply["outcome"], "opened");
}

#[test]
fn a_keepass_file_opens_through_a_mirror_and_saves_back() {
    let mut s = Service::new(9);
    let handle = new_vault(&mut s);
    let _ = login(&mut s, handle);
    let exported = secret_call(&mut s, "export.file", handle, json!({"format": "kdbx"}), b"kdbx-pass");
    let file = exported.blobs[0].clone();

    let args = r#"{"name":"Work"}"#;
    let blobs: [&[u8]; 1] = [&file];
    let opened = s
        .call("kdbx.open", Call { args, secret: b"kdbx-pass", blobs: &blobs, now_ms: 2000, ..Call::default() })
        .unwrap();
    let mirror = json_of(&opened)["handle"].as_u64().unwrap();
    let kind = call(&mut s, "remote.kind", mirror, json!({}));
    assert_eq!(json_of(&kind)["kind"], "kdbx");

    // Edits go through the same calls as any vault.
    let list = call(&mut s, "entry.list", mirror, json!({"sort": "title"}));
    let rows = json_of(&list);
    let id = rows[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(rows[0]["title"], "Mail");
    secret_call(&mut s, "entry.set_secret", mirror, json!({"id": id, "field": "password"}), b"changed-here");
    let made = call(&mut s, "entry.create", mirror, json!({"kind": "login", "title": "New one", "fields": {"username": "u"}}));
    let new_id = json_of(&made)["id"].as_str().unwrap().to_owned();
    secret_call(&mut s, "entry.set_secret", mirror, json!({"id": new_id, "field": "password"}), b"brand-new");

    let saved = call(&mut s, "remote.save", mirror, json!({}));
    let saved_file = saved.blobs[0].clone();

    // A fresh open of what was saved holds both changes.
    let blobs: [&[u8]; 1] = [&saved_file];
    let again = s
        .call("kdbx.open", Call { args, secret: b"kdbx-pass", blobs: &blobs, now_ms: 3000, ..Call::default() })
        .unwrap();
    let again = json_of(&again)["handle"].as_u64().unwrap();
    let list = json_of(&call(&mut s, "entry.list", again, json!({"sort": "title"})));
    let titles: Vec<&str> = list.as_array().unwrap().iter().map(|r| r["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Mail", "New one"]);
    let mail = list.as_array().unwrap().iter().find(|r| r["title"] == "Mail").unwrap()["id"].as_str().unwrap().to_owned();
    let revealed = call(&mut s, "entry.reveal", again, json!({"id": mail, "field": "password"}));
    assert_eq!(revealed.secret.as_ref().unwrap().as_slice(), b"changed-here");

    // A plain vault has no account behind it, and says so.
    assert!(s.call("remote.save", Call { handle, ..Call::default() }).is_err());
}

#[test]
fn keepass_groups_are_folders_through_the_mirror() {
    let mut s = Service::new(9);
    let handle = new_vault(&mut s);
    let id = login(&mut s, handle);
    let work = json_of(&call(&mut s, "folder.add", handle, json!({"name": "Work"})))["id"].as_str().unwrap().to_owned();
    call(&mut s, "entry.common", handle, json!({"id": id, "folder": work}));
    let exported = secret_call(&mut s, "export.file", handle, json!({"format": "kdbx"}), b"kdbx-pass");
    let file = exported.blobs[0].clone();

    let open = |s: &mut Service, file: &[u8], now_ms| {
        let blobs: [&[u8]; 1] = [file];
        let opened = s
            .call("kdbx.open", Call { args: r#"{"name":"Work"}"#, secret: b"kdbx-pass", blobs: &blobs, now_ms, ..Call::default() })
            .unwrap();
        json_of(&opened)["handle"].as_u64().unwrap()
    };
    let mirror = open(&mut s, &file, 2000);
    let folders = json_of(&call(&mut s, "folder.list", mirror, json!({})));
    assert_eq!(folders.as_array().unwrap().len(), 1);
    assert_eq!(folders[0]["name"], "Work");
    let group = folders[0]["id"].as_str().unwrap().to_owned();
    let mail = json_of(&call(&mut s, "entry.list", mirror, json!({})))[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(json_of(&call(&mut s, "entry.get", mirror, json!({"id": mail})))["folder"], group.as_str());

    // A new folder, a rename and a move, saved back as groups.
    let new = json_of(&call(&mut s, "folder.add", mirror, json!({"name": "Personal", "parent": group})))["id"].as_str().unwrap().to_owned();
    call(&mut s, "folder.rename", mirror, json!({"id": group, "name": "Job"}));
    call(&mut s, "entry.common", mirror, json!({"id": mail, "folder": new}));
    let saved = call(&mut s, "remote.save", mirror, json!({})).blobs[0].clone();

    let again = open(&mut s, &saved, 3000);
    let folders = json_of(&call(&mut s, "folder.list", again, json!({})));
    let mut names: Vec<&str> = folders.as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(names, ["Job", "Personal"]);
    let personal = folders.as_array().unwrap().iter().find(|f| f["name"] == "Personal").unwrap();
    assert_eq!(personal["id"], new.as_str());
    assert_eq!(personal["parent"], group.as_str());
    let mail = json_of(&call(&mut s, "entry.list", again, json!({})))[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(json_of(&call(&mut s, "entry.get", again, json!({"id": mail})))["folder"], new.as_str());

    // Removing a folder moves its items to the top level and the group to the recycle bin.
    call(&mut s, "folder.remove", again, json!({"id": new}));
    let saved = call(&mut s, "remote.save", again, json!({})).blobs[0].clone();
    let last = open(&mut s, &saved, 4000);
    let folders = json_of(&call(&mut s, "folder.list", last, json!({})));
    assert_eq!(folders.as_array().unwrap().len(), 1);
    let mail = json_of(&call(&mut s, "entry.list", last, json!({})))[0]["id"].as_str().unwrap().to_owned();
    assert!(json_of(&call(&mut s, "entry.get", last, json!({"id": mail})))["folder"].is_null());
}

#[cfg(feature = "net")]
#[test]
fn proxynova_cannot_be_asked_about_someone_else() {
    let mut s = Service::new(9);
    let handle = new_vault(&mut s);
    let id = login(&mut s, handle);
    let (email, secrets, ids) = s.comb_inputs(handle, "ME@example.com").unwrap();
    assert_eq!(email.as_str(), "me@example.com");
    assert_eq!(secrets.len(), 1);
    assert_eq!(ids, [id]);
    assert!(s.comb_inputs(handle, "stranger@example.com").is_err());
}

#[test]
fn a_shared_vault_opens_for_members_and_stops_opening_for_someone_removed() {
    let mut s = Service::new(9);
    let owner = new_vault(&mut s);
    let sibling = new_vault(&mut s);
    let stranger = new_vault(&mut s);

    let made = call(&mut s, "shared.create", owner, json!({"name": "Family", "my_name": "Owner"}));
    let file = json_of(&made)["file"].as_str().unwrap().to_owned();
    let (mut sealed, mut manifest) = (made.blobs[0].clone(), made.blobs[1].clone());

    // The sibling sends a code, the owner adds them, and the invitation comes back.
    let join = json_of(&call(&mut s, "shared.join_code", sibling, json!({"my_name": "Sibling"})));
    let code = join["code"].as_str().unwrap();
    let read = json_of(&call(&mut s, "shared.read_code", owner, json!({"code": code})));
    assert_eq!(read["name"], "Sibling");
    assert_eq!(read["fingerprint"], join["fingerprint"]);
    let args = json!({"file": file, "code": code}).to_string();
    let blobs: [&[u8]; 1] = [&manifest];
    let added = s.call("shared.add_member", Call { handle: owner, args: &args, blobs: &blobs, now_ms: 2000, ..Call::default() }).unwrap();
    let invite = json_of(&added)["invite"].as_str().unwrap().to_owned();
    manifest = added.blobs[0].clone();
    let pending = join["file"].as_str().unwrap();
    let accepted = json_of(&call(&mut s, "shared.accept", sibling, json!({"file": pending, "code": invite})));
    assert_eq!(accepted["file"], file.as_str());

    let open = |s: &mut Service, handle: u64, manifest: &[u8], sealed: &[u8]| {
        let args = json!({"file": file}).to_string();
        let blobs: [&[u8]; 2] = [manifest, sealed];
        s.call("shared.open", Call { handle, args: &args, blobs: &blobs, now_ms: 3000, ..Call::default() })
    };
    let opened = json_of(&open(&mut s, sibling, &manifest, &sealed).unwrap());
    assert_eq!(opened["name"], "Family");
    assert!(open(&mut s, stranger, &manifest, &sealed).is_err());

    // Listing shows both, and the owner marked.
    let args = json!({"file": file}).to_string();
    let blobs: [&[u8]; 1] = [&manifest];
    let listed = s.call("shared.members", Call { handle: owner, args: &args, blobs: &blobs, now_ms: 3000, ..Call::default() }).unwrap();
    let members = json_of(&listed);
    assert_eq!(members.as_array().unwrap().len(), 2);
    let removed_key = members.as_array().unwrap().iter().find(|m| m["owner"] == false).unwrap()["key"].as_str().unwrap().to_owned();

    // Removing them moves the vault to a new key. The owner follows and they cannot.
    let args = json!({"file": file, "key": removed_key}).to_string();
    let blobs: [&[u8]; 2] = [&manifest, &sealed];
    let gone = s.call("shared.remove_member", Call { handle: owner, args: &args, blobs: &blobs, now_ms: 4000, ..Call::default() }).unwrap();
    manifest = gone.blobs[0].clone();
    sealed = gone.blobs[1].clone();
    assert_eq!(json_of(&open(&mut s, owner, &manifest, &sealed).unwrap())["name"], "Family");
    assert!(open(&mut s, sibling, &manifest, &sealed).is_err());
}

#[test]
fn a_tag_icon_is_kept_in_the_vault_and_can_be_cleared() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    call(&mut s, "tags.set_icon", h, json!({"tag": "Work", "icon": "badge"}));
    call(&mut s, "tags.set_icon", h, json!({"tag": "Home", "icon": "home_storage"}));
    let icons = json_of(&call(&mut s, "tags.icons", h, json!({})));
    assert_eq!(icons, json!({"Home": "home_storage", "Work": "badge"}));
    call(&mut s, "tags.set_icon", h, json!({"tag": "Work", "icon": null}));
    assert_eq!(json_of(&call(&mut s, "tags.icons", h, json!({}))), json!({"Home": "home_storage"}));
}

#[test]
fn synced_settings_are_kept_in_the_vault_and_only_real_changes_count() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let set = json_of(&call(&mut s, "prefs.sync", h, json!({"values": {"layout": "grid", "gen_length": 32, "row_icons": false}})));
    assert_eq!(set["changed"], 3);
    let again = json_of(&call(&mut s, "prefs.sync", h, json!({"values": {"layout": "grid"}})));
    assert_eq!(again["changed"], 0);
    call(&mut s, "prefs.sync", h, json!({"values": {"row_icons": null}}));
    assert_eq!(json_of(&call(&mut s, "prefs.synced", h, json!({}))), json!({"gen_length": 32, "layout": "grid"}));
    let bad = json!({"values": {"Not A Key": 1}}).to_string();
    assert!(s.call("prefs.sync", Call { handle: h, args: &bad, ..Call::default() }).is_err());
}

#[test]
fn a_tag_renamed_keeps_its_place_and_merges_with_a_twin() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    call(&mut s, "entry.common", h, json!({"id": id, "tags": ["Work", "Mail", "Office"]}));
    call(&mut s, "entries.bulk", h, json!({"ids": [id], "op": "tag_rename", "tag": "Work", "to": "Job"}));
    assert_eq!(json_of(&call(&mut s, "entry.get", h, json!({"id": id})))["tags"], json!(["Job", "Mail", "Office"]));
    call(&mut s, "entries.bulk", h, json!({"ids": [id], "op": "tag_rename", "tag": "Office", "to": "Job"}));
    assert_eq!(json_of(&call(&mut s, "entry.get", h, json!({"id": id})))["tags"], json!(["Job", "Mail"]));
}

#[test]
fn a_colour_icon_or_folder_can_be_cleared_with_null() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    call(&mut s, "entry.common", h, json!({"id": id, "color": "120", "icon": "glyph:key", "destroy_at_ms": 2_000_000_000_000u64}));
    let set = json_of(&call(&mut s, "entry.get", h, json!({"id": id})));
    assert_eq!(set["color"], "120");
    call(&mut s, "entry.common", h, json!({"id": id, "color": null, "icon": null, "destroy_at_ms": null}));
    let cleared = json_of(&call(&mut s, "entry.get", h, json!({"id": id})));
    assert!(cleared["color"].is_null(), "{cleared}");
    assert!(cleared["icon"].is_null(), "{cleared}");
    assert!(cleared["destroy_at_ms"].is_null(), "{cleared}");
    // Left out, a field stays as it was.
    call(&mut s, "entry.common", h, json!({"id": id, "color": "200"}));
    call(&mut s, "entry.common", h, json!({"id": id, "pinned": true}));
    assert_eq!(json_of(&call(&mut s, "entry.get", h, json!({"id": id})))["color"], "200");
}

#[test]
fn a_code_becomes_a_login_and_keeps_its_code() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let reply = call(&mut s, "entry.create", h, json!({"kind": "otp", "title": "GitHub"}));
    let id = json_of(&reply)["id"].as_str().unwrap().to_owned();
    secret_call(&mut s, "entry.otp_set", h, json!({"id": id, "issuer": "GitHub"}), b"JBSWY3DPEHPK3PXP");
    let suggested = json_of(&call(&mut s, "categorise.suggest", h, json!({"id": id})));
    assert_eq!(suggested["categories"], json!(["Developer", "Authenticator"]));

    call(&mut s, "entry.convert", h, json!({"id": id, "kind": "login"}));
    call(&mut s, "entry.set", h, json!({"id": id, "fields": {"username": "me@example.com"}}));
    let entry = json_of(&call(&mut s, "entry.get", h, json!({"id": id})));
    assert_eq!(entry["kind"], "login");
    assert!(!entry["otp"].is_null(), "{entry}");
    assert_eq!(entry["title"], "GitHub");
    let code = call(&mut s, "otp.code", h, json!({"id": id}));
    assert_eq!(code.secret.as_ref().map(|s| s.len()), Some(6));
    let args = json!({"id": id, "kind": "login"}).to_string();
    assert!(s.call("entry.convert", Call { handle: h, args: &args, ..Call::default() }).is_err(), "a login is not converted again");
}

#[test]
fn qr_codes_are_read_from_a_picture() {
    let text = "otpauth://totp/GitHub:octo?secret=JBSWY3DPEHPK3PXP&issuer=GitHub";
    let code = qrcode::QrCode::new(text.as_bytes()).expect("qr");
    let width = code.width();
    // Four pixels a module, with a light border, in RGBA as a camera frame comes.
    let (scale, border) = (4, 4);
    let side = (width + 2 * border) * scale;
    let colours = code.to_colors();
    let mut rgba = vec![255u8; side * side * 4];
    for y in 0..side {
        for x in 0..side {
            let (mx, my) = ((x / scale).wrapping_sub(border), (y / scale).wrapping_sub(border));
            if mx < width && my < width && colours[my * width + mx] == qrcode::Color::Dark {
                rgba[(y * side + x) * 4..][..3].fill(0);
            }
        }
    }
    let mut s = Service::new(1);
    let args = json!({"width": side, "height": side, "rgba": true}).to_string();
    let reply = s
        .call("qr.read", Call { args: &args, blobs: &[&rgba], ..Call::default() })
        .expect("read");
    assert_eq!(json_of(&reply)["found"], 1);
    assert!(!reply.json.contains("JBSWY3DP"), "the code's text never rides in the view");
    let found: Vec<String> = serde_json::from_slice(reply.secret.as_deref().expect("secret")).expect("list");
    assert_eq!(found, vec![text.to_owned()]);
    // A picture with no code finds nothing, and a wrong size is refused.
    let blank = vec![200u8; 64 * 64];
    let args = json!({"width": 64, "height": 64}).to_string();
    let reply = s.call("qr.read", Call { args: &args, blobs: &[&blank], ..Call::default() }).expect("blank");
    assert_eq!(json_of(&reply)["found"], 0);
    let args = json!({"width": 65, "height": 64}).to_string();
    assert!(s.call("qr.read", Call { args: &args, blobs: &[&blank], ..Call::default() }).is_err());
}

#[test]
fn a_login_says_where_to_change_its_password() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    let detail = json_of(&call(&mut s, "entry.get", h, json!({"id": id})));
    // example.com is not on the list: no guessed link, only a domain for the app to ask.
    assert!(detail["change_password"].is_null());
    let reply = json_of(&call(&mut s, "site.change_password", 0, json!({"site": "https://login.example.com/in"})));
    assert!(reply["url"].is_null());
    assert_eq!(reply["ask"], "example.com");
    let reply = json_of(&call(&mut s, "site.change_password", 0, json!({"site": "https://www.23andme.com/login"})));
    assert_eq!(reply["url"], "https://you.23andme.com/user/edit/password/");
    assert!(reply["ask"].is_null());
    let reply = json_of(&call(&mut s, "site.change_password", 0, json!({"site": "http://192.168.1.1"})));
    assert!(reply["url"].is_null());
    assert!(reply["ask"].is_null());
}

#[test]
fn health_leaves_out_what_was_ignored_and_local_logins() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let weak = |s: &mut Service, title: &str, site: &str| {
        let reply = call(s, "entry.create", h, json!({"kind": "login", "title": title, "sites": [{"Url": site}]}));
        let id = json_of(&reply)["id"].as_str().unwrap().to_owned();
        secret_call(s, "entry.set_secret", h, json!({"id": id, "field": "password"}), b"password1");
        id
    };
    let mail = weak(&mut s, "Mail", "https://mail.example.com");
    let router = weak(&mut s, "Router", "http://192.168.1.1");
    let all = json_of(&call(&mut s, "health.report", h, json!({})));
    assert_eq!(all["weak"].as_array().unwrap().len(), 2);
    // Reused passwords come as one group per password.
    let groups = all["reused"].as_array().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].as_array().unwrap().len(), 2);
    assert!(groups[0].as_array().unwrap().contains(&json!(router)));
    let skipped = json_of(&call(&mut s, "health.report", h, json!({"skip_local": true})));
    assert_eq!(skipped["weak"], json!([mail.clone()]));
    let ignored = json_of(&call(&mut s, "health.report", h, json!({"skip_local": true, "ignored": {"weak": [mail]}})));
    assert_eq!(ignored["weak"], json!([]));
}

#[test]
fn a_wifi_network_comes_in_from_its_text_and_goes_out_as_a_qr_code() {
    let mut s = Service::new(1);
    let reply = s
        .call("wifi.parse", Call { secret: b"WIFI:T:WPA;S:Home;P:hunter22;;", ..Call::default() })
        .expect("parse");
    assert_eq!(json_of(&reply), json!({"ssid": "Home", "security": "wpa", "hidden": false}));
    assert_eq!(reply.secret.as_ref().map(|s| s.to_vec()), Some(b"hunter22".to_vec()), "the password comes back as the secret");
    assert!(s.call("wifi.parse", Call { secret: b"hello", ..Call::default() }).is_err());

    let h = new_vault(&mut s);
    let made = call(&mut s, "entry.create", h, json!({"kind": "wifi", "title": "Home", "fields": {"ssid": "Home", "security": "wpa"}}));
    let id = json_of(&made)["id"].as_str().unwrap().to_owned();
    secret_call(&mut s, "entry.set_secret", h, json!({"id": id, "field": "password"}), b"hunter22");
    let view = json_of(&call(&mut s, "wifi.qr", h, json!({"id": id})));
    let want = qrcode::QrCode::new(b"WIFI:T:WPA;S:Home;P:hunter22;;").unwrap();
    assert_eq!(view["size"], want.width());
    let rows: String = want.to_colors().iter().map(|c| if *c == qrcode::Color::Dark { '1' } else { '0' }).collect();
    assert_eq!(view["rows"], rows);
    call(&mut s, "entry.set", h, json!({"id": id, "fields": {"security": "eap"}}));
    let args = json!({"id": id}).to_string();
    assert!(s.call("wifi.qr", Call { handle: h, args: &args, ..Call::default() }).is_err(), "an enterprise network has no code");
}

#[test]
fn related_sites_and_apps_come_from_the_engine() {
    let mut s = Service::new(1);
    let args = json!({"title": "", "sites": ["facebook.com"]}).to_string();
    let found = json_of(&s.call("related.find", Call { args: &args, ..Call::default() }).expect("find"));
    assert!(found["sites"].as_array().unwrap().contains(&json!("messenger.com")), "{found}");
    assert!(found["apps"].as_array().unwrap().contains(&json!({"package": "com.facebook.orca", "name": "Messenger"})), "{found}");
    assert_eq!(found["name"], "Facebook");
    let apps = json_of(&s.call("related.apps", Call::default()).expect("apps"));
    assert!(apps.as_array().unwrap().iter().any(|a| a["package"] == "com.facebook.katana"));
}

#[test]
fn common_values_ride_with_the_fields() {
    let mut s = Service::new(1);
    let kinds = json_of(&s.call("kinds", Call::default()).expect("kinds"));
    let field = |kind: &str, key: &str| {
        kinds.as_array().unwrap().iter().find(|k| k["kind"] == kind).unwrap()["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["key"] == key)
            .unwrap()
            .clone()
    };
    assert!(field("database", "engine")["suggestions"].as_array().unwrap().contains(&json!("PostgreSQL")));
    assert!(field("api", "provider")["suggestions"].as_array().unwrap().contains(&json!("Anthropic")));
    assert!(field("document", "label")["suggestions"].as_array().unwrap().contains(&json!("Passport")));
    assert!(field("card", "issuer")["suggestions"].as_array().unwrap().contains(&json!("Visa")));
    assert!(field("login", "username").get("suggestions").is_none(), "a field without any leaves them out");
}

fn text_of(reply: &Reply) -> String {
    String::from_utf8(reply.secret.as_ref().unwrap().to_vec()).unwrap()
}

#[test]
fn changing_a_password_changes_the_one_typed_and_no_other() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    secret_call(&mut s, "slot.add", h, json!({"label": "Second", "action": "open"}), b"second");
    call(&mut s, "slot.remove", h, json!({"index": 0}));
    // This takes the free first place: it locks the vault, and must not be the one that is changed.
    secret_call(&mut s, "slot.add", h, json!({"label": "Lock", "action": "lock"}), b"lock it");
    let typed = |s: &mut Service, password: &[u8]| json_of(&secret_call(s, "vault.verify", h, json!({}), password));
    assert_eq!(typed(&mut s, b"wrong"), json!({"ok": false, "index": null}));
    assert_eq!(typed(&mut s, b"lock it"), json!({"ok": false, "index": null}));
    let found = typed(&mut s, b"second");
    assert_eq!(found, json!({"ok": true, "index": 1}));

    let args = json!({"index": found["index"]}).to_string();
    let taken = s.call("vault.change_password", Call { handle: h, args: &args, secret: b"lock it", ..Call::default() });
    assert!(taken.is_err(), "it would lock the vault, not open it");
    secret_call(&mut s, "vault.change_password", h, json!({"index": found["index"]}), b"third");
    assert_eq!(typed(&mut s, b"third")["index"], 1);
    assert_eq!(typed(&mut s, b"second")["ok"], false);
    let slots = json_of(&call(&mut s, "slot.list", h, json!({})));
    let labels: Vec<&Value> = slots.as_array().unwrap().iter().map(|s| &s["label"]).collect();
    assert_eq!(labels, ["Lock", "Second"]);
}

#[test]
fn shares_set_a_new_master_password_without_taking_the_kits_place() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    secret_call(&mut s, "slot.add", h, json!({"label": "Second", "action": "open"}), b"second");
    call(&mut s, "slot.remove", h, json!({"index": 0}));
    let kit = text_of(&call(&mut s, "emergency.kit", h, json!({"threshold": 2, "total": 2})));
    let shares: Vec<&str> = kit.lines().collect();
    let args = json!({"shares": shares}).to_string();
    let file = call(&mut s, "vault.save", h, json!({})).blobs[0].clone();
    let recovered = s.call("emergency.recover", Call { args: &args, blobs: &[&file], ..Call::default() }).unwrap();
    let back = json_of(&recovered)["handle"].as_u64().unwrap();
    let set = secret_call(&mut s, "emergency.set_password", back, json!({}), b"after");
    assert_eq!(json_of(&set)["index"], 2);
    let labels: Vec<Value> = json_of(&call(&mut s, "slot.list", back, json!({}))).as_array().unwrap().iter().map(|s| s["label"].clone()).collect();
    assert_eq!(labels, ["Emergency access", "Second", "Master password"]);
    let file = call(&mut s, "vault.save", back, json!({})).blobs[0].clone();
    s.call("emergency.recover", Call { args: &args, blobs: &[&file], ..Call::default() }).unwrap();
}

/// The seed RFC 4226 lists its codes for: 755224, 287082, 359152 and so on.
const HOTP: &[u8] = b"otpauth://hotp/Bank:me?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=0";

#[test]
fn a_counter_code_is_used_up_once_by_asking_and_never_by_filling() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    let page = json!({"id": id, "url": "https://example.com/login"});
    secret_call(&mut s, "entry.otp_set", h, json!({"id": id}), b"JBSWY3DPEHPK3PXP");
    let timed: Value = serde_json::from_str(&text_of(&call(&mut s, "match.fill", h, page.clone()))).unwrap();
    assert_eq!(timed["code"].as_str().unwrap().len(), 6);
    assert_eq!(json_of(&call(&mut s, "entry.list", h, json!({})))[0]["hotp"], false);

    secret_call(&mut s, "entry.otp_set", h, json!({"id": id}), HOTP);
    call(&mut s, "vault.save", h, json!({}));
    let row = json_of(&call(&mut s, "entry.list", h, json!({})))[0].clone();
    assert_eq!((&row["has_otp"], &row["hotp"]), (&json!(true), &json!(true)));
    assert_eq!(json_of(&call(&mut s, "match.web", h, json!({"url": page["url"]})))[0]["entry"]["hotp"], true);
    for _ in 0..2 {
        let filled: Value = serde_json::from_str(&text_of(&call(&mut s, "match.fill", h, page.clone()))).unwrap();
        assert_eq!(filled["password"], PASSWORD_MARKER);
        assert!(filled["code"].is_null(), "a fill hands out no counter code");
    }
    assert_eq!(json_of(&call(&mut s, "vault.info", h, json!({})))["dirty"], false, "filling changes nothing");

    assert_eq!(text_of(&call(&mut s, "otp.hotp_next", h, json!({"id": id}))), "755224");
    assert_eq!(json_of(&call(&mut s, "vault.info", h, json!({})))["dirty"], true);
    assert_eq!(text_of(&call(&mut s, "otp.hotp_next", h, json!({"id": id}))), "287082");

    // The counter is in the file, so a restart does not repeat a code.
    let file = call(&mut s, "vault.save", h, json!({})).blobs[0].clone();
    let key = call(&mut s, "vault.key_for_wrapping", h, json!({})).secret.unwrap();
    s.lock_all();
    let blobs: [&[u8]; 1] = [&file];
    let open = s.call("vault.open_key", Call { secret: &key, blobs: &blobs, ..Call::default() }).unwrap();
    let h = json_of(&open)["handle"].as_u64().unwrap();
    assert_eq!(text_of(&call(&mut s, "otp.hotp_next", h, json!({"id": id}))), "359152");
}

#[test]
fn a_security_question_is_reworded_and_removed_by_its_place() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    for (question, answer) in [("First pet", "Rex"), ("Street", "Elm"), ("School", "Oak")] {
        secret_call(&mut s, "entry.question_set", h, json!({"id": id, "question": question}), answer.as_bytes());
    }
    let questions = |s: &mut Service| json_of(&call(s, "entry.get", h, json!({"id": id})))["questions"].clone();
    let answer = |s: &mut Service, index: usize| text_of(&call(s, "entry.reveal_question", h, json!({"id": id, "index": index})));

    call(&mut s, "entry.question_meta", h, json!({"id": id, "index": 0, "question": " First pet's name "}));
    assert_eq!(questions(&mut s), json!(["First pet's name", "Street", "School"]));
    assert_eq!(answer(&mut s, 0), "Rex", "the answer stays");

    call(&mut s, "entry.question_remove", h, json!({"id": id, "index": 1}));
    assert_eq!(questions(&mut s), json!(["First pet's name", "School"]));
    assert_eq!(answer(&mut s, 1), "Oak");

    let mut refused = |method: &str, args: Value| {
        let args = args.to_string();
        s.call(method, Call { handle: h, args: &args, ..Call::default() }).unwrap_err().code
    };
    assert_eq!(refused("entry.question_meta", json!({"id": id, "index": 2, "question": "x"})), "invalid");
    assert_eq!(refused("entry.question_meta", json!({"id": id, "index": 0, "question": "  "})), "invalid");
    assert_eq!(refused("entry.question_remove", json!({"id": id, "index": 2})), "invalid");
    assert_eq!(questions(&mut s).as_array().unwrap().len(), 2);
}

#[test]
fn a_file_without_a_type_gets_one_from_its_name() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    let file: [&[u8]; 1] = [b"not really a picture"];
    for args in [json!({"id": id, "name": "scan.PNG", "mime": ""}), json!({"id": id, "name": "scan.png", "mime": "image/x-own"})] {
        let args = args.to_string();
        s.call("attachment.add", Call { handle: h, args: &args, blobs: &file, now_ms: 5, ..Call::default() }).unwrap();
    }
    let list = json_of(&call(&mut s, "entry.get", h, json!({"id": id})))["attachment_list"].clone();
    assert_eq!(list[0]["mime"], "image/png");
    assert_eq!(list[1]["mime"], "image/x-own", "a type that was given stays");
}

/// An item called `title` with `file` attached, and the name the file is kept under.
fn with_file(s: &mut Service, h: u64, title: &str, file: &[u8]) -> (String, String) {
    let id = json_of(&call(s, "entry.create", h, json!({"kind": "login", "title": title})))["id"].as_str().unwrap().to_owned();
    let args = json!({"id": id, "name": format!("{title}.txt")}).to_string();
    let reply = s.call("attachment.add", Call { handle: h, args: &args, blobs: &[file], now_ms: 1_700_000_000_000, ..Call::default() }).unwrap();
    let blob = json_of(&reply)["blob"].as_str().unwrap().to_owned();
    (id, blob)
}

#[test]
fn a_file_merged_into_another_item_is_not_deleted_until_nothing_lists_it() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let gone = |reply: &Reply| json_of(reply)["delete_blobs"].clone();

    // Merged by hand: the one in the trash goes first, then the one that stayed.
    let (keep, _) = with_file(&mut s, h, "Keep", b"one");
    let (extra, file) = with_file(&mut s, h, "Extra", b"two");
    call(&mut s, "entries.merge", h, json!({"keep": keep, "ids": [keep, extra]}));
    assert_eq!(gone(&call(&mut s, "entry.purge", h, json!({"id": extra}))), json!([]));
    let last = gone(&call(&mut s, "entry.purge", h, json!({"id": keep})));
    assert_eq!(last.as_array().unwrap().len(), 2);
    assert!(last.as_array().unwrap().contains(&json!(file)));

    // Merged by the health check, then taken off one of them.
    let (keep, _) = with_file(&mut s, h, "Keep", b"one");
    let (extra, _) = with_file(&mut s, h, "Extra", b"two");
    call(&mut s, "health.merge_duplicates", h, json!({"keep": keep, "remove": extra}));
    let lists = |s: &mut Service, id: &str| -> Vec<String> {
        let shown = json_of(&call(s, "entry.get", h, json!({"id": id})));
        shown["attachment_list"].as_array().unwrap().iter().map(|a| a["blob"].as_str().unwrap().to_owned()).collect()
    };
    let shared = lists(&mut s, &extra).into_iter().find(|blob| lists(&mut s, &keep).contains(blob)).unwrap();
    assert_eq!(gone(&call(&mut s, "attachment.remove", h, json!({"id": keep, "blob": shared}))), json!([]));
    assert_eq!(gone(&call(&mut s, "attachment.remove", h, json!({"id": extra, "blob": shared}))), json!([shared]));

    // Both holders in one go: the name comes back once.
    let (keep, _) = with_file(&mut s, h, "Keep", b"one");
    let (extra, file) = with_file(&mut s, h, "Extra", b"two");
    call(&mut s, "entries.merge", h, json!({"keep": keep, "ids": [keep, extra]}));
    let both = gone(&call(&mut s, "entries.bulk", h, json!({"ids": [extra, keep], "op": "purge"})));
    assert_eq!(both.as_array().unwrap().iter().filter(|b| **b == json!(file)).count(), 1);
}

#[test]
fn a_sweep_that_frees_no_file_still_wants_saving() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let id = login(&mut s, h);
    call(&mut s, "entry.trash", h, json!({"id": id}));
    call(&mut s, "vault.save", h, json!({}));
    let later = 1_700_000_000_000 + 400 * 86_400_000;
    let swept = s.call("vault.sweep", Call { handle: h, args: "{}", now_ms: later, ..Call::default() }).unwrap();
    assert_eq!(json_of(&swept), json!({"delete_blobs": [], "removed": 1}));
    assert_eq!(json_of(&call(&mut s, "vault.info", h, json!({})))["dirty"], json!(true));
}

#[test]
fn an_older_untyped_file_shows_a_type_without_being_changed() {
    use wmpass_core::model::{Attachment, Entry, Lww};
    let mut entry = Entry::default();
    let record = Attachment { blob: "b".into(), name: "photo.jpg".into(), ..Attachment::default() };
    entry.common.attachments = Lww::new(vec![record], wmpass_core::clock::Hlc::default());
    let shown = wmpass_session::detail(&entry);
    assert_eq!(shown.attachment_list[0].mime, "image/jpeg");
    assert_eq!(entry.common.attachments.v[0].mime, "");
}

#[test]
fn a_forgotten_vault_does_not_come_back_from_another_device() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let args = format!(r#"{{"name":"Inner",{FAST}}}"#);
    let made = s.call("linked.create", Call { handle: h, args: &args, secret: b"inner", now_ms: 2000, ..Call::default() }).unwrap();
    let file = json_of(&made)["file"].as_str().unwrap().to_owned();
    let waiting = json_of(&call(&mut s, "shared.join_code", h, json!({"my_name": "Me"})))["file"].as_str().unwrap().to_owned();
    let other = call(&mut s, "vault.save", h, json!({})).blobs[0].clone();
    assert_eq!(json_of(&call(&mut s, "linked.list", h, json!({}))).as_array().unwrap().len(), 2);

    for gone in [&file, &waiting] {
        assert_eq!(json_of(&call(&mut s, "linked.forget", h, json!({"file": gone})))["forgotten"], true);
    }
    assert_eq!(json_of(&call(&mut s, "linked.forget", h, json!({"file": file})))["forgotten"], false);
    let blobs: [&[u8]; 1] = [&other];
    s.call("vault.merge", Call { handle: h, blobs: &blobs, now_ms: 3000, ..Call::default() }).unwrap();
    assert_eq!(json_of(&call(&mut s, "linked.list", h, json!({}))), json!([]));
}

#[test]
fn an_accepted_invitation_leaves_no_waiting_one_behind() {
    let mut s = Service::new(1);
    let owner = new_vault(&mut s);
    let made = call(&mut s, "shared.create", owner, json!({"name": "Family", "my_name": "Ann"}));
    let shared = json_of(&made)["file"].as_str().unwrap().to_owned();
    let guest = new_vault(&mut s);
    let join = json_of(&call(&mut s, "shared.join_code", guest, json!({"my_name": "Ben"})));
    // Another of the guest's devices took this copy while the invitation was on its way.
    let early = call(&mut s, "vault.save", guest, json!({})).blobs[0].clone();
    let args = json!({"file": shared, "code": join["code"]}).to_string();
    let manifest: [&[u8]; 1] = [&made.blobs[1]];
    let added = s.call("shared.add_member", Call { handle: owner, args: &args, blobs: &manifest, now_ms: 5, ..Call::default() }).unwrap();
    call(&mut s, "shared.accept", guest, json!({"file": join["file"], "code": json_of(&added)["invite"]}));
    let blobs: [&[u8]; 1] = [&early];
    s.call("vault.merge", Call { handle: guest, blobs: &blobs, now_ms: 9, ..Call::default() }).unwrap();
    let links = json_of(&call(&mut s, "linked.list", guest, json!({})));
    assert_eq!(links.as_array().unwrap().len(), 1, "{links}");
    assert_eq!(links[0]["file"], shared);

    // Left, then invited again: the new link is the later one, so it stays.
    call(&mut s, "linked.forget", guest, json!({"file": shared}));
    let join = json_of(&call(&mut s, "shared.join_code", guest, json!({"my_name": "Ben"})));
    call(&mut s, "shared.accept", guest, json!({"file": join["file"], "code": json_of(&added)["invite"]}));
    let file = call(&mut s, "vault.save", guest, json!({})).blobs[0].clone();
    let blobs: [&[u8]; 1] = [&file];
    s.call("vault.merge", Call { handle: guest, blobs: &blobs, now_ms: 10, ..Call::default() }).unwrap();
    assert_eq!(json_of(&call(&mut s, "linked.list", guest, json!({})))[0]["file"], shared);
}

#[test]
fn a_site_password_follows_the_rules_of_the_domain_above() {
    let mut s = Service::new(1);
    // Costco takes 8 to 16 characters, one of each kind.
    let made = call(&mut s, "gen.for_site", 0, json!({"domain": "signin.costco.com", "length": 40}));
    let value = text_of(&made);
    let view = json_of(&made);
    assert_eq!((&view["site_rules"], &view["length"]), (&json!(true), &json!(16)));
    assert!(view["bits"].as_f64().unwrap() > 90.0);
    assert_eq!(value.len(), 16);
    assert!(value.chars().any(|c| c.is_ascii_punctuation()) && value.chars().any(|c| c.is_ascii_digit()));
    let plain = call(&mut s, "gen.for_site", 0, json!({"domain": "https://no-such-site.example/a", "length": 24}));
    assert_eq!(json_of(&plain)["site_rules"], false);
    assert_eq!(text_of(&plain).len(), 24);
}

#[test]
fn typed_websites_are_read_one_way() {
    let mut s = Service::new(1);
    let sites = json!({"sites": ["m.facebook.com/login", "http://192.168.1.1", "", "com.bkash.customerapp"]});
    let rows = json_of(&call(&mut s, "site.read", 0, sites));
    assert_eq!(rows[0], json!({"matcher": {"Url": "https://m.facebook.com/login"}, "host": "m.facebook.com", "domain": "facebook.com"}));
    assert_eq!(rows[1], json!({"matcher": {"Url": "http://192.168.1.1"}, "host": "192.168.1.1", "domain": null}));
    assert!(rows[2].is_null());
    assert_eq!(rows[3]["matcher"]["AndroidApp"]["package"], "com.bkash.customerapp");
    assert!(rows[3]["host"].is_null() && rows[3]["domain"].is_null());
}

#[test]
fn app_names_come_for_the_packages_asked_about() {
    let mut s = Service::new(1);
    let some = json_of(&call(&mut s, "related.apps", 0, json!({"packages": ["com.facebook.orca", "com.example.nothing"]})));
    assert_eq!(some, json!([{"package": "com.facebook.orca", "name": "Messenger"}]));
    assert!(json_of(&call(&mut s, "related.apps", 0, json!({}))).as_array().unwrap().len() > 300);
}

#[test]
fn searching_for_weak_follows_the_choices_the_vault_carries() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let mut weak = |title: &str, site: &str| {
        let reply = call(&mut s, "entry.create", h, json!({"kind": "login", "title": title, "sites": [{"Url": site}]}));
        let id = json_of(&reply)["id"].as_str().unwrap().to_owned();
        secret_call(&mut s, "entry.set_secret", h, json!({"id": id, "field": "password"}), b"password1");
        id
    };
    let mail = weak("Mail", "https://mail.example.com");
    let shop = weak("Shop", "https://shop.example.com");
    weak("Router", "http://192.168.1.1");
    let titles = |s: &mut Service| {
        let rows = json_of(&call(s, "entry.list", h, json!({"query": "weak", "sort": "title"})));
        rows.as_array().unwrap().iter().map(|r| r["title"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(titles(&mut s), vec!["Mail", "Shop"], "as the Health page counts them");
    call(&mut s, "prefs.sync", h, json!({"values": {"health_ignored": format!("weak:{mail},old:{shop}"), "health_skip_local": false}}));
    assert_eq!(titles(&mut s), vec!["Router", "Shop"]);

    // A choice made after the report keeps the breaches it was given.
    call(&mut s, "health.report", h, json!({"breached": {shop.clone(): 3}}));
    call(&mut s, "prefs.sync", h, json!({"values": {"health_ignored": ""}}));
    let rows = json_of(&call(&mut s, "entry.list", h, json!({"query": "breached"})));
    assert_eq!(rows[0]["id"], shop);
}

#[test]
fn a_vault_keeps_a_name_and_its_memory_follows_the_computers() {
    let mut s = Service::new(1);
    let reply = s
        .call("vault.create", Call { args: r#"{"name":"Test","kdf":{"memory_gib":2.0}}"#, secret: b"master", now_ms: 1000, ..Call::default() })
        .unwrap();
    let h = json_of(&reply)["handle"].as_u64().unwrap();
    assert_eq!(json_of(&call(&mut s, "vault.info", h, json!({})))["kdf"]["m_kib"], 64 * 1024);
    call(&mut s, "vault.rename", h, json!({"name": " Home "}));
    let err = s.call("vault.rename", Call { handle: h, args: r#"{"name":"  "}"#, ..Call::default() }).unwrap_err();
    assert_eq!(err.code, "invalid");
    assert_eq!(json_of(&call(&mut s, "vault.info", h, json!({})))["name"], "Home");
}

/// Android's `Base64` pads and uses `+` and `/`; the browser extension sends neither. A hash is
/// 32 bytes, which always pads, so a strict reader would refuse every sign-in from one of them.
#[test]
fn a_passkey_signs_whichever_base64_the_shell_speaks() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    for (handle, hash) in [
        ("-_-_-_-_-_-_-_-_-_-_-w", "-_v7-_v7-_v7-_v7-_v7-_v7-_v7-_v7-_v7-_v7-_s"),
        ("+/+/+/+/+/+/+/+/+/+/+w==", "+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/s="),
    ] {
        let made = json_of(&call(&mut s, "passkey.create", h, json!({
            "rp_id": "example.com", "rp_name": "Example", "user_handle": handle, "user_name": "me", "origin_host": "example.com",
        })));
        let signed = json_of(&call(&mut s, "passkey.sign", h, json!({
            "id": made["id"], "credential_id": made["credential_id"], "client_data_hash": hash, "origin_host": "example.com",
        })));
        assert_eq!(signed["user_handle"], "-_-_-_-_-_-_-_-_-_-_-w");
        assert_eq!(signed["credential_id"], made["credential_id"]);
    }
}

fn blob_call(s: &mut Service, method: &str, handle: u64, args: Value, blob: &[u8]) -> Reply {
    let args = args.to_string();
    s.call(method, Call { handle, args: &args, blobs: &[blob], now_ms: 1_700_000_000_000, ..Call::default() })
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn unsaved(s: &mut Service, handle: u64) -> bool {
    json_of(&call(s, "vault.info", handle, json!({})))["unsaved"].as_bool().unwrap()
}

fn unlock(s: &mut Service, file: &[u8], password: &[u8]) -> u64 {
    let reply = s.call("vault.open", Call { secret: password, blobs: &[file], ..Call::default() }).unwrap();
    json_of(&reply)["handle"].as_u64().expect("the password opens it")
}

#[test]
fn a_change_not_written_before_a_lock_is_held_and_taken_back() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let file = call(&mut s, "vault.save", h, json!({})).blobs.remove(0);
    assert!(unsaved(&mut s, h), "made, and not yet said to be on the disk");
    assert_eq!(json_of(&call(&mut s, "vault.saved", h, json!({})))["unsaved"], false);
    assert!(!unsaved(&mut s, h));
    login(&mut s, h);
    // The file is made and never arrives.
    call(&mut s, "vault.save", h, json!({}));
    assert!(unsaved(&mut s, h));
    let held = call(&mut s, "vault.hold", h, json!({}));
    s.lock_all();

    let h = unlock(&mut s, &file, b"master");
    let names = json_of(&call(&mut s, "vault.held", h, json!({})));
    assert_eq!(names["held"], json_of(&held)["held"]);
    assert_eq!(json_of(&blob_call(&mut s, "vault.take_back", h, json!({}), &held.blobs[0]))["changed"], true);
    assert!(unsaved(&mut s, h));
    assert_eq!(json_of(&call(&mut s, "entry.list", h, json!({"query": ""}))).as_array().unwrap().len(), 1);
    assert_eq!(json_of(&blob_call(&mut s, "vault.take_back", h, json!({}), &held.blobs[0]))["changed"], false);
}

#[test]
fn a_change_made_while_the_file_is_written_is_still_unsaved() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    call(&mut s, "vault.save", h, json!({}));
    login(&mut s, h);
    assert_eq!(json_of(&call(&mut s, "vault.saved", h, json!({})))["unsaved"], true);
}

#[test]
fn a_new_key_that_was_not_written_is_held_for_the_old_password() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let file = call(&mut s, "vault.save", h, json!({})).blobs.remove(0);
    call(&mut s, "vault.saved", h, json!({}));
    secret_call(&mut s, "vault.rekey", h, serde_json::from_str(&format!("{{{FAST}}}")).unwrap(), b"another");
    call(&mut s, "vault.save", h, json!({}));
    let held = call(&mut s, "vault.hold", h, json!({}));
    s.lock_all();
    let h = unlock(&mut s, &file, b"master");
    assert_eq!(json_of(&call(&mut s, "vault.held", h, json!({})))["held"], json_of(&held)["held"]);
    blob_call(&mut s, "vault.take_back", h, json!({}), &held.blobs[0]);
    let file = call(&mut s, "vault.save", h, json!({})).blobs.remove(0);
    // Written now, so what is held from here on is for the new password.
    call(&mut s, "vault.saved", h, json!({}));
    let next = json_of(&call(&mut s, "vault.hold", h, json!({})));
    assert_ne!(next["held"], json_of(&held)["held"]);
    s.lock_all();
    unlock(&mut s, &file, b"another");
}

#[test]
fn a_nested_vaults_change_is_held_for_the_one_around_it() {
    let mut s = Service::new(1);
    let h = new_vault(&mut s);
    let made = secret_call(&mut s, "linked.create", h, serde_json::from_str(&format!(r#"{{"name":"Work",{FAST}}}"#)).unwrap(), b"nested");
    let id = json_of(&made)["file"].as_str().unwrap().to_owned();
    let child = json_of(&blob_call(&mut s, "linked.open", h, json!({"file": id}), &made.blobs[0]))["handle"].as_u64().unwrap();
    login(&mut s, child);
    let args = json!({"outer": h, "file": id});
    let held = call(&mut s, "vault.hold", child, args.clone());
    // Neither half says enough on its own.
    for bad in [json!({"outer": h}), json!({"file": id})] {
        assert!(s.call("vault.hold", Call { handle: child, args: &bad.to_string(), ..Call::default() }).is_err());
    }
    call(&mut s, "vault.lock", child, json!({}));

    // A new key for the vault around it, while the change waits.
    secret_call(&mut s, "vault.rekey", h, serde_json::from_str(&format!("{{{FAST}}}")).unwrap(), b"another");
    let moved = blob_call(&mut s, "vault.move_held", h, json!({"file": id}), &held.blobs[0]);
    let file = call(&mut s, "vault.save", h, json!({})).blobs.remove(0);
    s.lock_all();
    let h = unlock(&mut s, &file, b"another");
    let names = json_of(&call(&mut s, "vault.held", h, json!({})));
    assert_eq!(names["linked"][0]["held"], json_of(&moved)["held"]);
    let child = json_of(&blob_call(&mut s, "linked.open", h, json!({"file": id}), &made.blobs[0]))["handle"].as_u64().unwrap();
    let args = json!({"outer": h, "file": id});
    let back = json_of(&blob_call(&mut s, "vault.take_back", child, args, &moved.blobs[0]));
    assert_eq!((&back["changed"], &back["name"]), (&json!(true), &json!("Work")));
    assert_eq!(json_of(&call(&mut s, "entry.list", child, json!({"query": ""}))).as_array().unwrap().len(), 1);
}

#[test]
fn a_keepass_files_held_copy_merges_into_the_file_as_it_is_now() {
    let mut s = Service::new(1);
    let source = new_vault(&mut s);
    login(&mut s, source);
    let base = secret_call(&mut s, "export.file", source, json!({"format": "kdbx"}), b"file password").blobs.remove(0);
    let open = |s: &mut Service, file: &[u8]| {
        let reply = s.call("kdbx.open", Call { args: r#"{"name":"File"}"#, secret: b"file password", blobs: &[file], ..Call::default() }).unwrap();
        json_of(&reply)["handle"].as_u64().unwrap()
    };
    let titles = |s: &mut Service, h: u64| -> Vec<String> {
        let rows = json_of(&call(s, "entry.list", h, json!({"query": ""})));
        rows.as_array().unwrap().iter().map(|r| r["title"].as_str().unwrap().to_owned()).collect()
    };
    // One copy with an item added here, which could not be written.
    let h = open(&mut s, &base);
    call(&mut s, "entry.create", h, json!({"kind": "login", "title": "Added here"}));
    let held = call(&mut s, "remote.save", h, json!({})).blobs.remove(0);
    assert!(unsaved(&mut s, h));
    assert!(s.call("vault.hold", Call { handle: h, ..Call::default() }).is_err(), "an account's own file is its copy");
    // And one written by KeePass meanwhile.
    let h = open(&mut s, &base);
    call(&mut s, "entry.create", h, json!({"kind": "login", "title": "Added there"}));
    let now = call(&mut s, "remote.save", h, json!({})).blobs.remove(0);
    s.lock_all();

    let h = open(&mut s, &now);
    assert_eq!(json_of(&blob_call(&mut s, "remote.take_back", h, json!({}), &held))["changed"], true);
    assert!(unsaved(&mut s, h));
    let after = call(&mut s, "remote.save", h, json!({})).blobs.remove(0);
    let h = open(&mut s, &after);
    assert_eq!(json_of(&blob_call(&mut s, "remote.take_back", h, json!({}), &held))["changed"], false);
    assert!(!unsaved(&mut s, h));
    let mut found = titles(&mut s, h);
    found.sort();
    assert_eq!(found, ["Added here", "Added there", "Mail"]);
}
