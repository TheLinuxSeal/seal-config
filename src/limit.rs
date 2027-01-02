//! What a field accepts besides its type: `in 0..3` or `each in ["a", "b"]`.

use crate::ast::{self, Literal, Number, Scalar, ValueType};
use crate::parser::quote;
use crate::types::{Val, convert_number};
use crate::{Error, Result};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::fmt;

/// The most allowed values that a message shows.
const MAX_IN_MESSAGE: usize = 10;
/// The most that the description of a field shows.
const MAX_IN_DESCRIPTION: usize = 30;
/// The longest text, in characters, that is compared with the allowed values to find a
/// similar one.
const MAX_COMPARED: usize = 50;
/// The longest list that is searched for a similar value, since there can be many mistakes.
const MAX_SEARCHED: usize = 500;

/// A limit that fits its field's type.
#[derive(Debug)]
pub struct Limit {
    ty: ValueType,
    allowed: Allowed,
}

#[derive(Debug)]
enum Allowed {
    Range(Val, Val),
    Values {
        /// As in the template.
        list: Vec<Choice>,
        set: HashSet<Choice>,
    },
}

/// One of the allowed values of a field.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Choice {
    Int(i128),
    String(String),
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Choice::Int(value) => write!(f, "{value}"),
            Choice::String(value) => f.write_str(&quote(value)),
        }
    }
}

impl Choice {
    fn of(value: &Val) -> Option<Choice> {
        match value {
            Val::Int(value) => Some(Choice::Int(*value)),
            Val::String(value) => Some(Choice::String(value.clone())),
            _ => None,
        }
    }
}

impl Limit {
    /// `path` is the field's path, as text.
    pub fn new(limit: &ast::Limit, ty: ValueType, path: &str) -> Result<Limit> {
        let fail = |message: String| Err(Error::new(limit.pos, message));
        let wrong_type = match &limit.allowed {
            ast::Allowed::Range(..) => matches!(ty.scalar, Scalar::Bool | Scalar::String),
            ast::Allowed::Values(_) => {
                matches!(ty.scalar, Scalar::Bool | Scalar::F32 | Scalar::F64)
            }
        };
        if wrong_type || ty.is_any() {
            let what = limit.allowed.describe();
            return fail(format!("`{path}` is a `{ty}`, which cannot have {what}"));
        }
        if ty.list && !limit.each {
            let message = "write `each in` to limit the items of a list";
            return fail(format!("`{path}` is a `{ty}`; {message}"));
        }
        if limit.each && !ty.list {
            return fail(format!(
                "`{path}` is a `{ty}`, not a list; remove the `each`"
            ));
        }
        let allowed = match &limit.allowed {
            ast::Allowed::Range(min, max) => {
                let bound = |number: &Number| {
                    convert_number(*number, ty.scalar).map_err(|message| {
                        Error::new(limit.pos, format!("invalid range: {message}"))
                    })
                };
                let (min, max) = (bound(min)?, bound(max)?);
                if min.compare(&max) == Some(Ordering::Greater) {
                    return fail("range is empty: its minimum is above its maximum".into());
                }
                Allowed::Range(min, max)
            }
            ast::Allowed::Values(values) => {
                let single = ValueType { list: false, ..ty };
                let (mut list, mut set) = (Vec::new(), HashSet::new());
                for (literal, pos) in values {
                    let value = match literal {
                        Literal::Number(Number::Int(value)) => Val::Int(*value),
                        Literal::Number(Number::Float { value, .. }) => Val::Float(*value),
                        Literal::String(value) => Val::String(value.clone()),
                    };
                    let value = value.convert(single).map_err(|message| {
                        Error::new(*pos, format!("invalid allowed value: {message}"))
                    })?;
                    let Some(choice) = Choice::of(&value) else {
                        continue;
                    };
                    if !set.insert(choice.clone()) {
                        return Err(Error::new(*pos, format!("{choice} is already in the list")));
                    }
                    list.push(choice);
                }
                Allowed::Values { list, set }
            }
        };
        Ok(Limit { ty, allowed })
    }

    /// The allowed values, or nothing for a range.
    pub fn choices(&self) -> &[Choice] {
        match &self.allowed {
            Allowed::Range(..) => &[],
            Allowed::Values { list, .. } => list,
        }
    }

    /// Checks a value of the field's type. For a mistake, returns a message about the value
    /// and the index of the item that it is about.
    pub fn check(&self, value: &Val) -> std::result::Result<(), (usize, String)> {
        let items = match value {
            Val::List(items) => items.as_slice(),
            value => std::slice::from_ref(value),
        };
        for (index, item) in items.iter().enumerate() {
            self.check_item(item).map_err(|message| (index, message))?;
        }
        Ok(())
    }

    fn check_item(&self, value: &Val) -> std::result::Result<(), String> {
        match &self.allowed {
            Allowed::Range(min, max) => {
                let outside = value.compare(min) == Some(Ordering::Less)
                    || value.compare(max) == Some(Ordering::Greater);
                if outside {
                    let (value, range) = (self.show(value), self.show_range(min, max));
                    return Err(format!("{value} is outside the range {range}"));
                }
            }
            Allowed::Values { list, set } => {
                // Nothing is known about the value of some fields yet.
                if let Some(choice) = Choice::of(value)
                    && !set.contains(&choice)
                {
                    let values = show_some(list, MAX_IN_MESSAGE);
                    let mut message = format!("{choice} is not one of {values}");
                    if let Some(similar) = similar(&choice, list) {
                        message += &format!("; did you mean {similar}?");
                    }
                    return Err(message);
                }
            }
        }
        Ok(())
    }

    fn show(&self, value: &Val) -> String {
        let data = value.data(self.ty);
        data.map_or(String::new(), |data| data.to_string())
    }

    fn show_range(&self, min: &Val, max: &Val) -> String {
        format!("{}..{}", self.show(min), self.show(max))
    }
}

/// As in a template, but shortened.
impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let each = if self.ty.list { "each " } else { "" };
        match &self.allowed {
            Allowed::Range(min, max) => write!(f, "{each}in {}", self.show_range(min, max)),
            Allowed::Values { list, .. } => {
                write!(f, "{each}in [{}]", show_some(list, MAX_IN_DESCRIPTION))
            }
        }
    }
}

fn show_some(list: &[Choice], most: usize) -> String {
    let shown: Vec<String> = list.iter().take(most).map(Choice::to_string).collect();
    let more = match list.len().saturating_sub(most) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    shown.join(", ") + &more
}

/// The allowed value that was probably meant, if only one is that similar.
fn similar<'a>(found: &Choice, list: &'a [Choice]) -> Option<&'a Choice> {
    let Choice::String(found) = found else {
        return None;
    };
    if list.len() > MAX_SEARCHED {
        return None;
    }
    let letters = |text: &str| -> Option<Vec<char>> {
        let letters: Vec<char> = text.to_lowercase().chars().take(MAX_COMPARED + 1).collect();
        (letters.len() <= MAX_COMPARED).then_some(letters)
    };
    let found = letters(found)?;
    let most = (found.len() / 3).max(1).min(found.len().saturating_sub(1));
    let mut best = None;
    let mut best_distance = most + 1;
    for choice in list {
        let Choice::String(text) = choice else {
            continue;
        };
        let Some(text) = letters(text) else {
            continue;
        };
        if text.len().abs_diff(found.len()) > most {
            continue;
        }
        let distance = distance(&found, &text);
        if distance < best_distance {
            (best, best_distance) = (Some(choice), distance);
        } else if distance == best_distance {
            best = None;
        }
    }
    best
}

/// How many letters to add, remove, replace or swap with the next one to get from one text
/// to the other.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let replaced = last[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut best = replaced.min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(before[j - 2] + 1);
            }
            row.push(best);
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_was_meant() {
        let list = |texts: &[&str]| -> Vec<Choice> {
            let texts = texts.iter().map(|text| Choice::String(text.to_string()));
            texts.collect()
        };
        for (found, texts, expected) in [
            ("hihg", &["low", "medium", "high"][..], Some("\"high\"")),
            ("High", &["low", "high"], Some("\"high\"")),
            ("medum", &["low", "medium"], Some("\"medium\"")),
            ("other", &["low", "high"], None),
            ("", &["a"], None),
            ("x", &["y"], None),
            // Both are as similar.
            ("bat", &["cat", "hat"], None),
            ("straße", &["strasse", "straße "], Some("\"straße \"")),
        ] {
            let list = list(texts);
            let found = similar(&Choice::String(found.into()), &list);
            assert_eq!(found.map(Choice::to_string).as_deref(), expected);
        }
        let long = "a".repeat(10_000);
        assert_eq!(
            similar(&Choice::String(long.clone()), &list(&[&long])),
            None
        );
    }
}
