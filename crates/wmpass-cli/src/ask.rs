//! Values that are asked for: passwords, and secrets for an item's fields. None is ever taken
//! as an argument, where other users and the shell's history could read it.

use std::io::{IsTerminal, Read};

use wmpass_core::{Secret, strength};

/// The least a KeePass export's password may have, the same in every app.
const EXPORT_LEAST: usize = 8;

/// The password of a vault, or of a file being imported.
pub fn password(prompt: &str) -> Result<Secret, String> {
    if let Ok(value) = std::env::var("WMPASS_PASSWORD") {
        return Ok(Secret::from(value));
    }
    hidden(prompt)
}

fn hidden(prompt: &str) -> Result<Secret, String> {
    rpassword::prompt_password(prompt)
        .map(Secret::from)
        .map_err(|e| format!("could not read the password: {e}"))
}

fn twice(prompt: &str, refuse: impl Fn(&Secret) -> Option<String>) -> Result<Secret, String> {
    let first = hidden(prompt)?;
    if let Some(why) = refuse(&first) {
        return Err(why);
    }
    if first == hidden("Again: ")? {
        Ok(first)
    } else {
        Err("those did not match".to_owned())
    }
}

/// A password that is new, typed twice. `refuse` says what is wrong with one, if anything is.
fn new_password(prompt: &str, refuse: impl Fn(&Secret) -> Option<String>) -> Result<Secret, String> {
    let refuse = |typed: &Secret| {
        if typed.is_empty() { Some("a password cannot be empty".to_owned()) } else { refuse(typed) }
    };
    let given = std::env::var("WMPASS_NEW_PASSWORD").or_else(|_| std::env::var("WMPASS_PASSWORD"));
    let Ok(value) = given else {
        return twice(prompt, refuse);
    };
    let value = Secret::from(value);
    refuse(&value).map_or(Ok(value), Err)
}

/// A password that will open a vault. A weak one is refused, as in the apps, unless `weak`.
pub fn new_vault_password(prompt: &str, weak: bool) -> Result<Secret, String> {
    new_password(prompt, |typed| {
        if weak {
            return None;
        }
        too_weak(typed.expose()).map(|why| format!("{why}. --weak takes it anyway"))
    })
}

/// A password that opens nothing, so it has nothing to protect and may be short.
pub fn new_duress_password(prompt: &str) -> Result<Secret, String> {
    new_password(prompt, |_| None)
}

/// The password of a file being written for another app.
pub fn new_export_password(prompt: &str) -> Result<Secret, String> {
    new_password(prompt, |typed| {
        (typed.expose().chars().count() < EXPORT_LEAST)
            .then(|| format!("use at least {EXPORT_LEAST} characters for the export's password"))
    })
}

/// Why a password is too weak to lock a vault with, or `None` when it will do. The other apps
/// hold a new vault to the same score.
fn too_weak(password: &str) -> Option<String> {
    if password.chars().count() < 8 {
        return Some("use at least 8 characters; four or five random words work well".to_owned());
    }
    let found = strength::assess(password, &[]);
    if found.score >= strength::STRONG_ENOUGH {
        return None;
    }
    let why = found.warning.unwrap_or_else(|| "That password is too easy to guess".to_owned());
    Some(format!("{}. Four or five random words work well", why.trim_end_matches('.')))
}

/// One line from standard input, or typed out of sight when that is a terminal. `None` when
/// there is nothing more to read.
pub fn line(prompt: &str) -> Result<Option<Secret>, String> {
    if std::io::stdin().is_terminal() {
        return hidden(prompt).map(Some);
    }
    let mut text = String::new();
    let read = std::io::stdin().read_line(&mut text).map_err(|e| e.to_string())?;
    chomp(&mut text);
    Ok((read > 0).then(|| Secret::from(text)))
}

/// The values of several secret fields: typed twice each in a terminal, and otherwise from
/// standard input, a line for each. A single one takes all of the input, so that a note or a key
/// of many lines fits.
pub fn values(keys: &[String]) -> Result<Vec<(String, Secret)>, String> {
    let missing = |key: &String| format!("nothing came in for {key}, so nothing was changed");
    if std::io::stdin().is_terminal() {
        return keys.iter().map(|key| Ok((key.clone(), twice(&format!("{key}: "), |_| None)?))).collect();
    }
    if let [key] = keys {
        let mut text = String::new();
        let read = std::io::stdin().read_to_string(&mut text).map_err(|e| e.to_string())?;
        if read == 0 {
            return Err(missing(key));
        }
        chomp(&mut text);
        return Ok(vec![(key.clone(), Secret::from(text))]);
    }
    keys.iter().map(|key| Ok((key.clone(), line("")?.ok_or_else(|| missing(key))?))).collect()
}

fn chomp(text: &mut String) {
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vault_password_has_to_be_hard_to_guess() {
        assert!(too_weak("pw").is_some_and(|why| why.contains("at least 8")));
        assert!(too_weak("password1").is_some_and(|why| why.ends_with("random words work well")));
        assert_eq!(too_weak("correct-horse-battery-staple-9"), None);
    }

    #[test]
    fn one_line_ending_goes_and_the_rest_stays() {
        for (text, left) in [("a\n", "a"), ("a\r\n", "a"), ("a\nb\n\n", "a\nb\n"), (" a ", " a "), ("\n", "")] {
            let mut text = text.to_owned();
            chomp(&mut text);
            assert_eq!(text, left);
        }
    }
}
