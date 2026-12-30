//! The most the agent may take: tokens and money, for a session and for a day, as the user set
//! them. Before a request that would begin with a limit reached, the user is asked; going on
//! allows as much again. A request is not cut short, so the last one may go past the limit.
//!
//! Money is counted by the prices the user gave for models (`ai.prices`), each currency by
//! itself; what a model without a price takes counts in tokens only.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, PoisonError};

use devforge_ai::Usage;
use devforge_base::Result;
use devforge_store::rusqlite::{Connection, params};
use devforge_store::{Store, sql_error};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The name of the call the user is asked with; the page knows it (`agentModel.ts`).
pub const ASKED: &str = "spending_limit";

pub const PRICES: &str = "ai.prices";
pub const SESSION_TOKENS: &str = "ai.sessionTokens";
pub const DAY_TOKENS: &str = "ai.dayTokens";
pub const SESSION_COST: &str = "ai.sessionCost";
pub const DAY_COST: &str = "ai.dayCost";

/// What requests took, kept apart from the sessions: deleting one does not give a day its
/// tokens back. Only the last days are kept.
pub const TABLE: &str = "CREATE TABLE ai_agent_spent (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    session INTEGER NOT NULL,
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    usage TEXT NOT NULL
);
CREATE INDEX ai_agent_spent_at ON ai_agent_spent (at);
CREATE INDEX ai_agent_spent_session ON ai_agent_spent (session);";

/// When the day began on this computer, in milliseconds.
const TODAY: &str =
    "CAST(strftime('%s', 'now', 'localtime', 'start of day', 'utc') AS INTEGER) * 1000";

/// For a million tokens.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Price {
    input: f64,
    /// Input the service had in its cache; as other input when not given.
    cached: Option<f64>,
    output: f64,
    #[serde(default)]
    currency: String,
}

/// The prices by `<provider> <model>`; what is none is left out.
fn prices(setting: Option<Value>) -> HashMap<String, Price> {
    let Some(Value::Object(prices)) = setting else {
        return HashMap::new();
    };
    prices
        .into_iter()
        .filter_map(|(model, price)| Some((model, serde_json::from_value(price).ok()?)))
        .collect()
}

#[allow(clippy::cast_precision_loss)] // Far fewer tokens than would lose one.
fn cost(usage: &Usage, price: &Price) -> f64 {
    let input = (usage.input + usage.cache_write) as f64 * price.input;
    let cached = usage.cache_read as f64 * price.cached.unwrap_or(price.input);
    (input + cached + usage.output as f64 * price.output) / 1_000_000.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Span {
    Session,
    Day,
}

/// A limit that is reached.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reached {
    pub span: Span,
    /// The currency of an amount of money; none for tokens.
    pub currency: Option<String>,
    pub spent: f64,
    pub limit: f64,
}

impl Reached {
    pub fn input(&self) -> Value {
        json!(self)
    }
}

/// What was taken: tokens, and money by its currency.
#[derive(Debug, Default, PartialEq)]
struct Taken {
    tokens: f64,
    money: BTreeMap<String, f64>,
}

/// The session, or the day by when it began, with the currency: what a permission to go on is
/// for.
type For = (Span, i64, Option<String>);

/// What was spent and what the user allowed beyond the limits, until the program ends.
#[derive(Debug, Default)]
pub struct Spending {
    allowed: Mutex<HashMap<For, f64>>,
}

/// Reads a setting.
pub type Setting<'a> = &'a dyn Fn(&str) -> Option<Value>;

impl Spending {
    /// Counts what a request of `session` took.
    pub fn add(store: &Store, session: i64, provider: &str, model: &str, usage: &Usage) {
        let usage = serde_json::to_string(usage).unwrap_or_else(|_| "{}".into());
        let kept = store.with(|db| {
            db.execute(
                "INSERT INTO ai_agent_spent (at, session, provider, model, usage)
                 VALUES (CAST(strftime('%s', 'now') AS INTEGER) * 1000, ?1, ?2, ?3, ?4)",
                params![session, provider, model, usage],
            )
            .map_err(|e| sql_error(&e))?;
            // Sessions the user goes on with keep all of theirs.
            db.execute(
                &format!(
                    "DELETE FROM ai_agent_spent WHERE at < {TODAY}
                     AND session NOT IN (SELECT id FROM ai_agent_session)"
                ),
                [],
            )
            .map(|_| ())
            .map_err(|e| sql_error(&e))
        });
        if let Err(error) = kept {
            tracing::warn!(code = error.code(), %error, "what the agent took was not counted");
        }
    }

    fn taken(
        db: &Connection,
        filter: &str,
        value: i64,
        prices: &HashMap<String, Price>,
    ) -> Result<Taken> {
        let sql = format!("SELECT provider || ' ' || model, usage FROM ai_agent_spent {filter}");
        let mut query = db.prepare(&sql).map_err(|e| sql_error(&e))?;
        let rows = query
            .query_map(params![value], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| sql_error(&e))?;
        let mut taken = Taken::default();
        for row in rows {
            let (model, usage) = row.map_err(|e| sql_error(&e))?;
            let usage: Usage = serde_json::from_str(&usage).unwrap_or_default();
            #[allow(clippy::cast_precision_loss)] // As above.
            let tokens = (usage.input + usage.output + usage.cache_read + usage.cache_write) as f64;
            taken.tokens += tokens;
            if let Some(price) = prices.get(&model) {
                *taken.money.entry(price.currency.clone()).or_default() += cost(&usage, price);
            }
        }
        Ok(taken)
    }

    /// The limit that keeps `session` from another request, unless the user allowed more.
    pub fn reached(
        &self,
        store: &Store,
        session: i64,
        setting: Setting<'_>,
    ) -> Result<Option<Reached>> {
        let limit = |key: &str| {
            let limit = setting(key).and_then(|value| value.as_f64());
            limit.filter(|limit| *limit > 0.0)
        };
        let spans = [
            (Span::Session, limit(SESSION_TOKENS), limit(SESSION_COST)),
            (Span::Day, limit(DAY_TOKENS), limit(DAY_COST)),
        ];
        if spans
            .iter()
            .all(|(_, tokens, cost)| tokens.is_none() && cost.is_none())
        {
            return Ok(None);
        }
        let prices = prices(setting(PRICES));
        for (span, tokens, cost) in spans {
            if tokens.is_none() && cost.is_none() {
                continue;
            }
            let (id, taken) = store.with(|db| {
                let (filter, id) = match span {
                    Span::Session => ("WHERE session = ?1", session),
                    Span::Day => (
                        "WHERE at >= ?1",
                        db.query_row(&format!("SELECT {TODAY}"), [], |row| row.get(0))
                            .map_err(|e| sql_error(&e))?,
                    ),
                };
                Ok((id, Self::taken(db, filter, id, &prices)?))
            })?;
            let all =
                tokens
                    .map(|limit| (None, taken.tokens, limit))
                    .into_iter()
                    .chain(taken.money.iter().filter_map(|(currency, spent)| {
                        Some((Some(currency.clone()), *spent, cost?))
                    }));
            for (currency, spent, limit) in all {
                let allowed = self
                    .lock()
                    .get(&(span, id, currency.clone()))
                    .copied()
                    .unwrap_or(limit)
                    .max(limit);
                if spent >= allowed {
                    return Ok(Some(Reached {
                        span,
                        currency,
                        spent,
                        limit,
                    }));
                }
            }
        }
        Ok(None)
    }

    /// Lets the session, or everything of the day, take as much again as the limit says.
    pub fn allow(&self, store: &Store, session: i64, reached: &Reached) -> Result<()> {
        let id = match reached.span {
            Span::Session => session,
            Span::Day => store.with(|db| {
                db.query_row(&format!("SELECT {TODAY}"), [], |row| row.get(0))
                    .map_err(|e| sql_error(&e))
            })?,
        };
        self.lock().insert(
            (reached.span, id, reached.currency.clone()),
            reached.spent + reached.limit,
        );
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<For, f64>> {
        self.allowed.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
#[path = "ai_spending_test.rs"]
mod tests;
