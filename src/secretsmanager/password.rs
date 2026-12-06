//! `GetRandomPassword`: a password from the kinds of character asked for,
//! with at least one of each unless told otherwise.

use std::hash::{BuildHasher, RandomState};

use serde_json::{Value, json};

use super::invalid;
use crate::json_input::Input;
use crate::protocol::Fault;

const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
const PUNCTUATION: &str = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

/// A random number below `below`, from the system's random keys.
fn below(below: usize, round: u64) -> usize {
    (RandomState::new().hash_one(round) % below as u64) as usize
}

pub fn random(input: &Input) -> Result<Value, Fault> {
    let length = input.number("PasswordLength").unwrap_or(32);
    if !(1..=4096).contains(&length) {
        return Err(invalid("PasswordLength must be between 1 and 4096."));
    }
    let excluded: Vec<char> = input
        .text("ExcludeCharacters")
        .unwrap_or("")
        .chars()
        .collect();
    let off = |name: &str| input.flag(name).unwrap_or(false);
    let mut kinds: Vec<Vec<char>> = [
        (LOWER, off("ExcludeLowercase")),
        (UPPER, off("ExcludeUppercase")),
        (DIGITS, off("ExcludeNumbers")),
        (PUNCTUATION, off("ExcludePunctuation")),
        (" ", !off("IncludeSpace")),
    ]
    .into_iter()
    .filter(|(_, excluded)| !excluded)
    .map(|(chars, _)| chars.chars().filter(|c| !excluded.contains(c)).collect())
    .filter(|chars: &Vec<char>| !chars.is_empty())
    .collect();
    if kinds.is_empty() {
        return Err(invalid(
            "The request excludes every character a password could have.",
        ));
    }
    let each = input.flag("RequireEachIncludedType").unwrap_or(true);
    // A space alone isn't a kind to require.
    let required: Vec<usize> = (0..kinds.len()).filter(|&i| kinds[i] != [' ']).collect();
    if each && (length as usize) < required.len() {
        return Err(invalid(
            "PasswordLength is too short to include each kind of character.",
        ));
    }
    let all: Vec<char> = kinds.iter().flatten().copied().collect();
    let mut round = 0u64;
    let mut next = |limit: usize| {
        round += 1;
        below(limit, round)
    };
    let mut password: Vec<char> = (0..length).map(|_| all[next(all.len())]).collect();
    if each {
        // One of each kind, in random places that differ.
        let mut places: Vec<usize> = (0..password.len()).collect();
        for &kind in &required {
            let place = places.remove(next(places.len()));
            let chars = &mut kinds[kind];
            password[place] = chars[next(chars.len())];
        }
    }
    Ok(json!({ "RandomPassword": password.into_iter().collect::<String>() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn password(input: serde_json::Value) -> String {
        random(&Input::from(input)).unwrap()["RandomPassword"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn has_each_kind_asked_for() {
        for _ in 0..50 {
            let p = password(json!({"PasswordLength": 8}));
            assert_eq!(p.chars().count(), 8);
            assert!(p.chars().any(|c| c.is_ascii_lowercase()));
            assert!(p.chars().any(|c| c.is_ascii_uppercase()));
            assert!(p.chars().any(|c| c.is_ascii_digit()));
            assert!(p.chars().any(|c| PUNCTUATION.contains(c)));
            assert!(!p.contains(' '));
        }
        assert_eq!(password(json!({})).len(), 32);
        assert_ne!(password(json!({})), password(json!({})));
    }

    #[test]
    fn leaves_out_what_its_told_to() {
        let p = password(json!({
            "PasswordLength": 64,
            "ExcludePunctuation": true,
            "ExcludeCharacters": "aeiou0",
        }));
        assert!(
            p.chars()
                .all(|c| c.is_ascii_alphanumeric() && !"aeiou0".contains(c))
        );
        let digits = password(json!({
            "ExcludeLowercase": true, "ExcludeUppercase": true, "ExcludePunctuation": true,
        }));
        assert!(digits.chars().all(|c| c.is_ascii_digit()));
        assert!(random(&Input::from(json!({"PasswordLength": 0}))).is_err());
        assert!(random(&Input::from(json!({"PasswordLength": 2}))).is_err());
    }
}
