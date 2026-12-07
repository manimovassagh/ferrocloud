//! The database engines there are, and what each needs: the official
//! image and its versions, where it keeps data, how it's told its user,
//! how to see it's ready, and the commands run in it.

use super::records::Database;

/// One version of an engine, and the image tag that runs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Release {
    /// The version reported when only the major one is asked for.
    pub version: &'static str,
    /// The major version: `17`, `8.4`, `10.11`.
    pub major: &'static str,
    pub tag: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Postgres,
    Mysql,
    Mariadb,
}

const POSTGRES: &[Release] = &[
    Release {
        version: "13.22",
        major: "13",
        tag: "13-alpine",
    },
    Release {
        version: "14.19",
        major: "14",
        tag: "14-alpine",
    },
    Release {
        version: "15.14",
        major: "15",
        tag: "15-alpine",
    },
    Release {
        version: "16.10",
        major: "16",
        tag: "16-alpine",
    },
    Release {
        version: "17.6",
        major: "17",
        tag: "17-alpine",
    },
    Release {
        version: "18.1",
        major: "18",
        tag: "18-alpine",
    },
];

const MYSQL: &[Release] = &[
    Release {
        version: "8.0.43",
        major: "8.0",
        tag: "8.0",
    },
    Release {
        version: "8.4.6",
        major: "8.4",
        tag: "8.4",
    },
];

const MARIADB: &[Release] = &[
    Release {
        version: "10.6.23",
        major: "10.6",
        tag: "10.6",
    },
    Release {
        version: "10.11.14",
        major: "10.11",
        tag: "10.11",
    },
    Release {
        version: "11.4.8",
        major: "11.4",
        tag: "11.4",
    },
    Release {
        version: "11.8.3",
        major: "11.8",
        tag: "11.8",
    },
];

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Postgres, Kind::Mysql, Kind::Mariadb];

    /// By its name: `postgres`, `mysql`, `mariadb`.
    pub fn of(engine: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == engine)
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Postgres => "postgres",
            Kind::Mysql => "mysql",
            Kind::Mariadb => "mariadb",
        }
    }

    /// For people: `PostgreSQL`.
    pub fn title(self) -> &'static str {
        match self {
            Kind::Postgres => "PostgreSQL",
            Kind::Mysql => "MySQL",
            Kind::Mariadb => "MariaDB",
        }
    }

    /// Its versions, oldest first.
    pub fn releases(self) -> &'static [Release] {
        match self {
            Kind::Postgres => POSTGRES,
            Kind::Mysql => MYSQL,
            Kind::Mariadb => MARIADB,
        }
    }

    /// The one used when no version is asked for.
    pub fn default_release(self) -> Release {
        match self {
            Kind::Postgres => POSTGRES[4],
            Kind::Mysql => MYSQL[1],
            Kind::Mariadb => MARIADB[2],
        }
    }

    /// The release for a version asked for (`16`, `16.3`, `8.0.35`), and
    /// the version to report; None for one it doesn't have.
    pub fn release(self, asked: Option<&str>) -> Option<(String, Release)> {
        let Some(asked) = asked.filter(|a| !a.is_empty()) else {
            let release = self.default_release();
            return Some((release.version.to_owned(), release));
        };
        self.releases().iter().find_map(|release| {
            if asked == release.major {
                Some((release.version.to_owned(), *release))
            } else if asked.starts_with(&format!("{}.", release.major)) {
                Some((asked.to_owned(), *release))
            } else {
                None
            }
        })
    }

    /// The release a reported version is of.
    pub fn release_of(self, version: &str) -> Release {
        self.release(Some(version))
            .map_or(self.default_release(), |(_, r)| r)
    }

    /// The image for a release, from `registry` (Docker Hub's official
    /// images when empty).
    pub fn image(self, release: Release, registry: &str) -> String {
        let name = match self {
            Kind::Postgres => "postgres",
            Kind::Mysql => "mysql",
            Kind::Mariadb => "mariadb",
        };
        if registry.is_empty() {
            format!("{name}:{}", release.tag)
        } else {
            format!("{}/{name}:{}", registry.trim_end_matches('/'), release.tag)
        }
    }

    /// The port it listens on in its container.
    pub fn port(self) -> u16 {
        match self {
            Kind::Postgres => 5432,
            Kind::Mysql | Kind::Mariadb => 3306,
        }
    }

    /// Where it keeps its data in its container.
    pub fn data_dir(self, release: Release) -> &'static str {
        match self {
            // From 18, the image keeps a folder per major version there.
            Kind::Postgres if release.major == "18" => "/var/lib/postgresql",
            Kind::Postgres => "/var/lib/postgresql/data",
            Kind::Mysql | Kind::Mariadb => "/var/lib/mysql",
        }
    }

    /// The user names it keeps for itself.
    pub fn reserved_user(self, user: &str) -> bool {
        match self {
            Kind::Postgres => false,
            Kind::Mysql | Kind::Mariadb => {
                user.eq_ignore_ascii_case("root") || user.starts_with("mysql.")
            }
        }
    }

    /// What its image is told at the first start: the user, password and
    /// database.
    pub fn env(self, db: &Database) -> Vec<String> {
        match self {
            Kind::Postgres => vec![
                format!("POSTGRES_USER={}", db.user),
                format!("POSTGRES_PASSWORD={}", db.password),
                format!(
                    "POSTGRES_DB={}",
                    db.database.as_deref().unwrap_or("postgres")
                ),
            ],
            Kind::Mysql | Kind::Mariadb => {
                let prefix = if self == Kind::Mysql {
                    "MYSQL"
                } else {
                    "MARIADB"
                };
                let mut env = vec![format!("{prefix}_ROOT_PASSWORD={}", db.root_password)];
                if let Some(database) = &db.database {
                    env.push(format!("{prefix}_DATABASE={database}"));
                }
                env
            }
        }
    }

    /// Files run once, at the first start, from `/docker-entrypoint-initdb.d`:
    /// for MySQL and MariaDB, the user, allowed everything (their images
    /// would allow it one database only).
    pub fn init_files(self, db: &Database) -> Vec<(String, String)> {
        match self {
            Kind::Postgres => Vec::new(),
            Kind::Mysql | Kind::Mariadb => vec![(
                "00-ferrocloud-user.sql".to_owned(),
                format!(
                    "CREATE USER '{user}'@'%' IDENTIFIED BY '{password}';\n\
                     GRANT ALL PRIVILEGES ON *.* TO '{user}'@'%' WITH GRANT OPTION;\n\
                     FLUSH PRIVILEGES;\n",
                    user = db.user,
                    password = sql_text(&db.password),
                ),
            )],
        }
    }

    /// A shell command that succeeds once it takes connections from
    /// outside: not while its image sets it up, which it does with the
    /// network off.
    pub fn health(self) -> &'static str {
        match self {
            Kind::Postgres => {
                "pg_isready -q -h 127.0.0.1 -U \"$POSTGRES_USER\" -d \"$POSTGRES_DB\""
            }
            Kind::Mysql => "mysqladmin ping -h 127.0.0.1 --silent",
            Kind::Mariadb => "mariadb-admin ping -h 127.0.0.1 --silent",
        }
    }

    /// Runs `sql` in it as the one who can do anything.
    fn sql(self, db: &Database, sql: &str) -> Vec<String> {
        match self {
            Kind::Postgres => vec![
                "psql".into(),
                "-U".into(),
                db.user.clone(),
                "-d".into(),
                "postgres".into(),
                "-tAc".into(),
                sql.into(),
            ],
            Kind::Mysql | Kind::Mariadb => vec![
                if self == Kind::Mysql {
                    "mysql"
                } else {
                    "mariadb"
                }
                .into(),
                "-uroot".into(),
                format!("-p{}", db.root_password),
                "-N".into(),
                "-B".into(),
                "-e".into(),
                sql.into(),
            ],
        }
    }

    /// The command that changes the user's password to `password`.
    pub fn set_password(self, db: &Database, password: &str) -> Vec<String> {
        let sql = match self {
            Kind::Postgres => format!("ALTER USER \"{}\" WITH PASSWORD '{}'", db.user, password),
            Kind::Mysql | Kind::Mariadb => {
                format!(
                    "ALTER USER '{}'@'%' IDENTIFIED BY '{}'",
                    db.user,
                    sql_text(password)
                )
            }
        };
        self.sql(db, &sql)
    }

    /// The command that prints how many connections it has now.
    pub fn connections(self, db: &Database) -> Vec<String> {
        let sql = match self {
            Kind::Postgres => {
                "SELECT count(*) FROM pg_stat_activity WHERE backend_type = 'client backend'"
            }
            Kind::Mysql | Kind::Mariadb => {
                "SELECT VARIABLE_VALUE FROM performance_schema.global_status WHERE VARIABLE_NAME = 'Threads_connected'"
            }
        };
        self.sql(db, sql)
    }

    /// The command that prints the version it runs: `17.12`.
    pub fn server_version(self, db: &Database) -> Vec<String> {
        let sql = match self {
            Kind::Postgres => "SHOW server_version",
            Kind::Mysql | Kind::Mariadb => "SELECT VERSION()",
        };
        self.sql(db, sql)
    }

    /// The command that prints how many bytes its databases take.
    pub fn size(self, db: &Database) -> Vec<String> {
        let sql = match self {
            Kind::Postgres => "SELECT sum(pg_database_size(datname)) FROM pg_database",
            Kind::Mysql | Kind::Mariadb => {
                "SELECT COALESCE(SUM(data_length + index_length), 0) FROM information_schema.TABLES"
            }
        };
        self.sql(db, sql)
    }
}

/// A version as a server prints it, as RDS words it: `17.12`, from
/// `17.12 (Debian…)` or `11.4.9-MariaDB-ubu2404`.
pub fn plain_version(text: &str) -> Option<String> {
    let version: String = text
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let version = version.trim_end_matches('.');
    version.contains('.').then(|| version.to_owned())
}

/// Text inside single quotes in MySQL, whose backslashes escape.
fn sql_text(text: &str) -> String {
    text.replace('\\', "\\\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_releases_for_versions_asked() {
        let (version, release) = Kind::Postgres.release(Some("16")).unwrap();
        assert_eq!((version.as_str(), release.tag), ("16.10", "16-alpine"));
        let (version, release) = Kind::Postgres.release(Some("16.3")).unwrap();
        assert_eq!((version.as_str(), release.tag), ("16.3", "16-alpine"));
        assert_eq!(Kind::Postgres.release(None).unwrap().0, "17.6");
        assert_eq!(Kind::Mysql.release(Some("8.0.35")).unwrap().1.tag, "8.0");
        assert_eq!(
            Kind::Mariadb.release(Some("10.11.6")).unwrap().1.tag,
            "10.11"
        );
        assert!(Kind::Postgres.release(Some("9.6")).is_none());
        assert!(Kind::Mysql.release(Some("5.7.44")).is_none());
        assert_eq!(Kind::of("mariadb"), Some(Kind::Mariadb));
        assert_eq!(Kind::of("oracle-ee"), None);
    }

    #[test]
    fn names_images_and_where_data_is() {
        let release = Kind::Postgres.default_release();
        assert_eq!(Kind::Postgres.image(release, ""), "postgres:17-alpine");
        assert_eq!(
            Kind::Postgres.image(release, "mirror.gcr.io/library/"),
            "mirror.gcr.io/library/postgres:17-alpine"
        );
        assert_eq!(Kind::Postgres.data_dir(release), "/var/lib/postgresql/data");
        assert_eq!(
            Kind::Postgres.data_dir(Kind::Postgres.release(Some("18")).unwrap().1),
            "/var/lib/postgresql"
        );
    }

    #[test]
    fn reads_versions_servers_print() {
        assert_eq!(plain_version("17.12\n").as_deref(), Some("17.12"));
        assert_eq!(
            plain_version("11.4.9-MariaDB-ubu2404").as_deref(),
            Some("11.4.9")
        );
        assert_eq!(plain_version("8.4.7").as_deref(), Some("8.4.7"));
        assert_eq!(plain_version("oops"), None);
    }

    #[test]
    fn sets_mysql_users_up() {
        let db = Database {
            user: "admin".into(),
            password: r"pa\ss".into(),
            root_password: "r00t".into(),
            database: Some("shop".into()),
            ..Default::default()
        };
        assert_eq!(
            Kind::Mysql.env(&db),
            ["MYSQL_ROOT_PASSWORD=r00t", "MYSQL_DATABASE=shop"]
        );
        let (name, sql) = &Kind::Mariadb.init_files(&db)[0];
        assert!(name.ends_with(".sql"));
        assert!(sql.contains(r"CREATE USER 'admin'@'%' IDENTIFIED BY 'pa\\ss';"));
        assert!(Kind::Mysql.reserved_user("ROOT"));
        assert!(!Kind::Postgres.reserved_user("root"));
        let command = Kind::Mysql.set_password(&db, "new");
        assert_eq!(command[..3], ["mysql", "-uroot", "-pr00t"]);
        assert_eq!(
            command.last().unwrap(),
            "ALTER USER 'admin'@'%' IDENTIFIED BY 'new'"
        );
    }
}
