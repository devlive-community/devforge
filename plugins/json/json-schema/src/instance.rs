//! A document as validation sees it: values that know where they stand.

/// A range of bytes in the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
}

/// A value of the document.
#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    /// The whole value.
    pub span: Span,
    /// Where a problem with the value as a whole is shown: the value itself for a scalar; for
    /// an object or an array, the key it is the value of, or its opening bracket.
    pub mark: Span,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Instance>),
    Object(Vec<Property>),
    /// What the document holds here is not a value (a syntax error): nothing is checked.
    Invalid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    pub key: String,
    pub key_span: Span,
    pub value: Instance,
}

impl Instance {
    /// The JSON type name of the value: `integer` for whole numbers.
    pub fn type_name(&self) -> &'static str {
        match &self.kind {
            Kind::Null => "null",
            Kind::Bool(_) => "boolean",
            Kind::Number(n) if n.fract() == 0.0 => "integer",
            Kind::Number(_) => "number",
            Kind::String(_) => "string",
            Kind::Array(_) => "array",
            Kind::Object(_) => "object",
            Kind::Invalid => "invalid",
        }
    }

    /// The value as `serde_json` has it, to compare with `enum` and `const`.
    pub fn to_value(&self) -> serde_json::Value {
        use serde_json::Value;
        match &self.kind {
            Kind::Null | Kind::Invalid => Value::Null,
            Kind::Bool(b) => Value::Bool(*b),
            Kind::Number(n) => number_value(*n),
            Kind::String(s) => Value::String(s.clone()),
            Kind::Array(items) => Value::Array(items.iter().map(Self::to_value).collect()),
            Kind::Object(properties) => Value::Object(
                properties
                    .iter()
                    .map(|p| (p.key.clone(), p.value.to_value()))
                    .collect(),
            ),
        }
    }
}

/// A number as `serde_json` would read it: whole numbers as integers, so that `1` and `1.0`
/// compare equal to a schema's `1`.
pub(crate) fn number_value(n: f64) -> serde_json::Value {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        // Exact: the value is whole and well within i64.
        #[allow(clippy::cast_possible_truncation)]
        return serde_json::Value::from(n as i64);
    }
    serde_json::Number::from_f64(n).map_or(serde_json::Value::Null, serde_json::Value::Number)
}
