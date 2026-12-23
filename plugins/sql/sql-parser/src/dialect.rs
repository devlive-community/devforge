//! The database a script is written for, as far as it changes where its strings, names,
//! comments and statements end.

/// A family of databases.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Dialect {
    /// Not known: what most databases agree on.
    #[default]
    Generic,
    /// MySQL and MariaDB.
    MySql,
    PostgreSql,
    Sqlite,
    Oracle,
    SqlServer,
}

/// Words and signs only one family writes, in lower case, with how much each says.
const SIGNS: &[(&str, Dialect, usize)] = &[
    ("`", Dialect::MySql, 1),
    ("engine=", Dialect::MySql, 3),
    ("engine =", Dialect::MySql, 3),
    ("auto_increment", Dialect::MySql, 3),
    ("\ndelimiter ", Dialect::MySql, 3),
    ("/*!", Dialect::MySql, 2),
    ("$$", Dialect::PostgreSql, 3),
    ("::", Dialect::PostgreSql, 1),
    ("bigserial", Dialect::PostgreSql, 3),
    (" serial", Dialect::PostgreSql, 2),
    ("plpgsql", Dialect::PostgreSql, 3),
    ("jsonb", Dialect::PostgreSql, 2),
    ("timestamptz", Dialect::PostgreSql, 2),
    ("on conflict", Dialect::PostgreSql, 1),
    ("from stdin", Dialect::PostgreSql, 3),
    ("autoincrement", Dialect::Sqlite, 3),
    ("pragma ", Dialect::Sqlite, 3),
    ("without rowid", Dialect::Sqlite, 3),
    ("varchar2", Dialect::Oracle, 3),
    ("number(", Dialect::Oracle, 2),
    ("sysdate", Dialect::Oracle, 1),
    ("\n/\n", Dialect::Oracle, 3),
    ("\ngo\n", Dialect::SqlServer, 3),
    ("nvarchar", Dialect::SqlServer, 2),
    ("identity(", Dialect::SqlServer, 2),
    ("[dbo]", Dialect::SqlServer, 3),
    ("dbo.", Dialect::SqlServer, 2),
];
/// How much of a script is looked at.
const LOOKED_AT: usize = 256 * 1024;
/// How often one sign counts, so that a long script's many backquotes do not hide the rest.
const MOST: usize = 5;

impl Dialect {
    /// The family `text` looks written for; [`Dialect::Generic`] when nothing tells.
    pub fn detect(text: &str) -> Self {
        let mut end = text.len().min(LOOKED_AT);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let looked = text[..end].to_ascii_lowercase().replace("\r\n", "\n");
        let mut scores: Vec<(Self, usize)> = Vec::new();
        for (sign, dialect, weight) in SIGNS {
            let score = looked.matches(sign).take(MOST).count() * weight;
            if score == 0 {
                continue;
            }
            match scores.iter_mut().find(|(d, _)| d == dialect) {
                Some((_, sum)) => *sum += score,
                None => scores.push((*dialect, score)),
            }
        }
        let best = scores.iter().map(|(_, score)| *score).max().unwrap_or(0);
        let mut first = scores.iter().filter(|(_, score)| *score == best);
        match (first.next(), first.next()) {
            (Some((dialect, _)), None) => *dialect,
            _ => Self::Generic,
        }
    }

    /// The family a setting names; `None` for one unknown.
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "generic" => Self::Generic,
            "mysql" => Self::MySql,
            "postgresql" => Self::PostgreSql,
            "sqlite" => Self::Sqlite,
            "oracle" => Self::Oracle,
            "sqlserver" => Self::SqlServer,
            _ => return None,
        })
    }
}

#[cfg(test)]
#[path = "dialect_test.rs"]
mod tests;
