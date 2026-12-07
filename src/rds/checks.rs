//! What identifiers, user names, passwords and database names may be, as
//! RDS checks them, with its messages.

use super::{combination, invalid};
use crate::databases::Kind;
use crate::protocol::Fault;

/// An instance's, snapshot's or group's identifier: 1 to 63 letters,
/// digits or hyphens, starting with a letter, no two hyphens together and
/// none at the end. Kept in lower case, as RDS keeps them.
pub fn identifier(field: &str, text: &str) -> Result<String, Fault> {
    let ok = (1..=63).contains(&text.len())
        && text.starts_with(|c: char| c.is_ascii_alphabetic())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !text.ends_with('-')
        && !text.contains("--");
    if !ok {
        return Err(invalid(format!(
            "The parameter {field} is not a valid identifier. Identifiers must begin with a letter; \
             must contain only ASCII letters, digits, and hyphens; and must not end with a hyphen or contain two consecutive hyphens."
        )));
    }
    Ok(text.to_ascii_lowercase())
}

/// The engine asked for, among those ferrocloud runs.
pub fn engine(text: &str) -> Result<Kind, Fault> {
    Kind::of(text).ok_or_else(|| {
        invalid(format!(
            "Invalid DB engine: {text}. ferrocloud runs postgres, mysql and mariadb."
        ))
    })
}

/// The master user's name: letters, digits and underscores, starting with
/// a letter; up to 16 for MySQL and MariaDB, 63 for PostgreSQL.
pub fn user(kind: Kind, text: &str) -> Result<(), Fault> {
    let most = if kind == Kind::Postgres { 63 } else { 16 };
    let ok = (1..=most).contains(&text.len())
        && text.starts_with(|c: char| c.is_ascii_alphabetic())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok {
        return Err(invalid(format!(
            "The parameter MasterUsername is not a valid identifier. MasterUsername must be 1 to {most} letters, digits or underscores, starting with a letter."
        )));
    }
    if kind.reserved_user(text) {
        return Err(invalid(format!(
            "MasterUsername {text} cannot be used as it is a reserved word used by the engine"
        )));
    }
    Ok(())
}

/// The master password: 8 to 41 printable ASCII characters (128 for
/// PostgreSQL), without `/`, `'`, `"`, `@` or spaces.
pub fn password(kind: Kind, text: &str) -> Result<(), Fault> {
    let most = if kind == Kind::Postgres { 128 } else { 41 };
    if !(8..=most).contains(&text.len()) {
        return Err(invalid(format!(
            "The parameter MasterUserPassword is not a valid password because it is shorter than 8 characters or longer than {most}."
        )));
    }
    if !text
        .chars()
        .all(|c| c.is_ascii_graphic() && !"/'\"@".contains(c))
    {
        return Err(invalid(
            "The parameter MasterUserPassword is not a valid password. Only printable ASCII characters besides '/', '@', '\"', ' ' may be used.",
        ));
    }
    Ok(())
}

/// The first database's name: letters, digits and underscores, starting
/// with a letter, up to 63 (64 for MySQL and MariaDB).
pub fn database_name(kind: Kind, text: &str) -> Result<(), Fault> {
    let most = if kind == Kind::Postgres { 63 } else { 64 };
    let ok = (1..=most).contains(&text.len())
        && text.starts_with(|c: char| c.is_ascii_alphabetic())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok {
        return Err(invalid(format!(
            "DBName must begin with a letter and contain only alphanumeric characters, up to {most}."
        )));
    }
    Ok(())
}

/// A port: 1150 to 65535, as RDS takes them.
pub fn port(text: &str) -> Result<u16, Fault> {
    text.parse::<u16>()
        .ok()
        .filter(|p| *p >= 1150)
        .ok_or_else(|| {
            invalid(format!(
                "Invalid port {text}: it must be between 1150 and 65535."
            ))
        })
}

/// A whole number field, when it's there.
pub fn number(field: &str, text: Option<&str>) -> Result<Option<i64>, Fault> {
    text.map(|t| {
        t.parse::<i64>()
            .map_err(|_| invalid(format!("{field} must be a number, not {t}")))
    })
    .transpose()
}

/// A true-or-false field, when it's there.
pub fn flag(text: Option<&str>) -> Option<bool> {
    text.map(|t| t.eq_ignore_ascii_case("true"))
}

/// The version asked for, as one of the engine's.
pub fn version(
    kind: Kind,
    text: Option<&str>,
) -> Result<(String, crate::databases::engines::Release), Fault> {
    kind.release(text).ok_or_else(|| {
        let majors: Vec<&str> = kind.releases().iter().map(|r| r.major).collect();
        combination(format!(
            "Cannot find version {} for {}. ferrocloud runs versions {}.",
            text.unwrap_or_default(),
            kind.name(),
            majors.join(", ")
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_identifiers() {
        assert_eq!(
            identifier("DBInstanceIdentifier", "App-DB").unwrap(),
            "app-db"
        );
        for bad in ["", "1db", "db-", "a--b", "db_1"] {
            assert!(identifier("X", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn checks_users_and_passwords() {
        assert!(user(Kind::Postgres, "app").is_ok());
        assert!(user(Kind::Mysql, "root").is_err());
        assert!(user(Kind::Mysql, "a_name_too_long_x").is_err());
        assert!(password(Kind::Postgres, "s3cret-pass").is_ok());
        assert!(password(Kind::Mysql, "short").is_err());
        assert!(password(Kind::Mysql, "has@sign1").is_err());
        assert!(password(Kind::Mysql, "has space").is_err());
        assert_eq!(port("5433").unwrap(), 5433);
        assert!(port("80").is_err());
        assert_eq!(version(Kind::Postgres, Some("16")).unwrap().0, "16.10");
        assert_eq!(
            version(Kind::Mysql, Some("5.7")).unwrap_err().code,
            "InvalidParameterCombination"
        );
    }
}
