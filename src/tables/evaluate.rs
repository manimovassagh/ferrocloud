//! Running parsed expressions against an item: whether a condition
//! holds, what an update makes of an item, and what a projection keeps.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use super::expression::{Comparison, Condition, Operand, Path, SetOperand, SetValue, Step, Update};
use super::value::{Item, Value};

/// The value at `path`, if there is one.
pub fn get<'a>(item: &'a Item, path: &Path) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    let Step::Name(name) = first else { return None };
    let mut value = item.get(name)?;
    for step in rest {
        value = match (step, value) {
            (Step::Name(name), Value::M(map)) => map.get(name)?,
            (Step::Index(i), Value::L(list)) => list.get(*i)?,
            _ => return None,
        };
    }
    Some(value)
}

fn operand(item: &Item, operand: &Operand) -> Result<Option<Value>, String> {
    Ok(match operand {
        Operand::Value(value) => Some(value.clone()),
        Operand::Path(path) => get(item, path).cloned(),
        Operand::Size(path) => match get(item, path) {
            None => None,
            Some(value) => Some(Value::N(super::number::Number::from_i64(
                size_of(value)? as i64
            ))),
        },
    })
}

fn size_of(value: &Value) -> Result<usize, String> {
    Ok(match value {
        Value::S(s) => s.chars().count(),
        Value::B(b) => b.len(),
        Value::M(m) => m.len(),
        Value::L(l) => l.len(),
        Value::Ss(s) => s.len(),
        Value::Ns(s) => s.len(),
        Value::Bs(s) => s.len(),
        other => {
            return Err(format!(
                "Invalid ConditionExpression: Incorrect operand type for operator or function; operator or function: size, operand type: {}",
                other.kind()
            ));
        }
    })
}

/// Whether `condition` holds for `item` (an empty item when there's none).
pub fn holds(condition: &Condition, item: &Item) -> Result<bool, String> {
    Ok(match condition {
        Condition::And(a, b) => holds(a, item)? && holds(b, item)?,
        Condition::Or(a, b) => holds(a, item)? || holds(b, item)?,
        Condition::Not(c) => !holds(c, item)?,
        Condition::Exists(path) => get(item, path).is_some(),
        Condition::NotExists(path) => get(item, path).is_none(),
        Condition::Compare(a, comparison, b) => {
            let (a, b) = (operand(item, a)?, operand(item, b)?);
            match (a, b) {
                (Some(a), Some(b)) => compare(&a, *comparison, &b),
                _ => *comparison == Comparison::NotEqual,
            }
        }
        Condition::Between(value, low, high) => {
            match (
                operand(item, value)?,
                operand(item, low)?,
                operand(item, high)?,
            ) {
                (Some(v), Some(l), Some(h)) => {
                    if l.order(&h) == Some(Ordering::Greater) {
                        return Err(format!(
                            "Invalid ConditionExpression: The BETWEEN operator requires upper bound to be greater than or equal to lower bound; lower bound operand: AttributeValue: {{{}}}, upper bound operand: AttributeValue: {{{}}}",
                            l.to_json(),
                            h.to_json()
                        ));
                    }
                    compare(&v, Comparison::GreaterOrEqual, &l)
                        && compare(&v, Comparison::LessOrEqual, &h)
                }
                _ => false,
            }
        }
        Condition::In(value, options) => match operand(item, value)? {
            None => false,
            Some(v) => {
                let mut found = false;
                for option in options {
                    if operand(item, option)?.as_ref() == Some(&v) {
                        found = true;
                    }
                }
                found
            }
        },
        Condition::Type(path, kind) => {
            let Some(Value::S(kind)) = operand(item, kind)? else {
                return Err("Invalid ConditionExpression: Incorrect operand type for operator or function; operator or function: attribute_type".into());
            };
            const KINDS: [&str; 10] = ["S", "N", "B", "BOOL", "NULL", "M", "L", "SS", "NS", "BS"];
            if !KINDS.contains(&kind.as_str()) {
                return Err(format!(
                    "Invalid ConditionExpression: Invalid attribute type name found; type: {kind}, valid types: {{B,NULL,SS,BOOL,L,BS,N,NS,S,M}}"
                ));
            }
            get(item, path).is_some_and(|v| v.kind() == kind)
        }
        Condition::BeginsWith(value, prefix) => {
            match (operand(item, value)?, operand(item, prefix)?) {
                (Some(Value::S(v)), Some(Value::S(p))) => v.starts_with(&p),
                (Some(Value::B(v)), Some(Value::B(p))) => v.starts_with(&p),
                _ => false,
            }
        }
        Condition::Contains(value, part) => match (operand(item, value)?, operand(item, part)?) {
            (Some(Value::S(v)), Some(Value::S(p))) => v.contains(&p),
            (Some(Value::B(v)), Some(Value::B(p))) => {
                p.is_empty() || v.windows(p.len()).any(|w| w == p.as_slice())
            }
            (Some(Value::Ss(set)), Some(Value::S(p))) => set.contains(&p),
            (Some(Value::Ns(set)), Some(Value::N(p))) => set.contains(&p),
            (Some(Value::Bs(set)), Some(Value::B(p))) => set.contains(&p),
            (Some(Value::L(list)), Some(p)) => list.contains(&p),
            _ => false,
        },
    })
}

fn compare(a: &Value, comparison: Comparison, b: &Value) -> bool {
    match comparison {
        Comparison::Equal => a == b,
        Comparison::NotEqual => a != b,
        _ => match a.order(b) {
            None => false,
            Some(order) => match comparison {
                Comparison::Less => order == Ordering::Less,
                Comparison::LessOrEqual => order != Ordering::Greater,
                Comparison::Greater => order == Ordering::Greater,
                _ => order != Ordering::Less,
            },
        },
    }
}

const BAD_PATH: &str = "The document path provided in the update expression is invalid for update";

fn wrong_type(operator: &str, value: &Value) -> String {
    format!(
        "Invalid UpdateExpression: Incorrect operand type for operator or function; operator: {operator}, operand type: {}",
        kind_name(value)
    )
}

fn kind_name(value: &Value) -> &'static str {
    match value {
        Value::S(_) => "STRING",
        Value::N(_) => "NUMBER",
        Value::B(_) => "BINARY",
        Value::Bool(_) => "BOOLEAN",
        Value::Null => "NULL",
        Value::M(_) => "MAP",
        Value::L(_) => "LIST",
        Value::Ss(_) => "STRING SET",
        Value::Ns(_) => "NUMBER SET",
        Value::Bs(_) => "BINARY SET",
    }
}

fn set_operand(item: &Item, operand: &SetOperand) -> Result<Value, String> {
    match operand {
        SetOperand::Value(value) => Ok(value.clone()),
        SetOperand::Path(path) => get(item, path).cloned().ok_or_else(|| {
            "The provided expression refers to an attribute that does not exist in the item"
                .to_owned()
        }),
        SetOperand::IfNotExists(path, fallback) => match get(item, path) {
            Some(value) => Ok(value.clone()),
            None => set_operand(item, fallback),
        },
        SetOperand::ListAppend(a, b) => match (set_operand(item, a)?, set_operand(item, b)?) {
            (Value::L(mut a), Value::L(b)) => {
                a.extend(b);
                Ok(Value::L(a))
            }
            (Value::L(_), other) | (other, _) => Err(wrong_type("list_append", &other)),
        },
    }
}

fn set_value(item: &Item, value: &SetValue) -> Result<Value, String> {
    let numbers = |a: &SetOperand,
                   b: &SetOperand,
                   operator: &str|
     -> Result<(super::number::Number, super::number::Number), String> {
        match (set_operand(item, a)?, set_operand(item, b)?) {
            (Value::N(a), Value::N(b)) => Ok((a, b)),
            (Value::N(_), other) | (other, _) => Err(wrong_type(operator, &other)),
        }
    };
    let overflow = || {
        "Number overflow. Attempting to store a number with magnitude larger than supported range"
            .to_owned()
    };
    match value {
        SetValue::Plain(operand) => set_operand(item, operand),
        SetValue::Plus(a, b) => {
            let (a, b) = numbers(a, b, "+")?;
            Ok(Value::N(a.add(&b).ok_or_else(overflow)?))
        }
        SetValue::Minus(a, b) => {
            let (a, b) = numbers(a, b, "-")?;
            Ok(Value::N(a.subtract(&b).ok_or_else(overflow)?))
        }
    }
}

/// The value at `path`, to change: the parent must exist.
fn place<'a>(item: &'a mut Item, path: &Path) -> Result<Option<&'a mut Value>, String> {
    let (first, rest) = path.split_first().ok_or(BAD_PATH)?;
    let Step::Name(name) = first else {
        return Err(BAD_PATH.into());
    };
    let Some(mut value) = item.get_mut(name) else {
        return if rest.is_empty() {
            Ok(None)
        } else {
            Err(BAD_PATH.into())
        };
    };
    for (i, step) in rest.iter().enumerate() {
        let last = i + 1 == rest.len();
        let next = match (step, value) {
            (Step::Name(name), Value::M(map)) => map.get_mut(name),
            (Step::Index(at), Value::L(list)) => list.get_mut(*at),
            _ => return Err(BAD_PATH.into()),
        };
        match next {
            Some(next) => value = next,
            None if last => return Ok(None),
            None => return Err(BAD_PATH.into()),
        }
    }
    Ok(Some(value))
}

fn put_at(item: &mut Item, path: &Path, new: Value) -> Result<(), String> {
    let (last, parent) = path.split_last().ok_or(BAD_PATH)?;
    if parent.is_empty() {
        let Step::Name(name) = last else {
            return Err(BAD_PATH.into());
        };
        item.insert(name.clone(), new);
        return Ok(());
    }
    let parent = place(item, &parent.to_vec())?.ok_or(BAD_PATH)?;
    match (last, parent) {
        (Step::Name(name), Value::M(map)) => {
            map.insert(name.clone(), new);
        }
        (Step::Index(at), Value::L(list)) => {
            if *at < list.len() {
                list[*at] = new;
            } else {
                list.push(new);
            }
        }
        _ => return Err(BAD_PATH.into()),
    }
    Ok(())
}

fn remove_at(item: &mut Item, path: &Path) -> Result<(), String> {
    let (last, parent) = path.split_last().ok_or(BAD_PATH)?;
    if parent.is_empty() {
        if let Step::Name(name) = last {
            item.remove(name);
        }
        return Ok(());
    }
    let Some(parent) = place(item, &parent.to_vec())? else {
        return Ok(());
    };
    match (last, parent) {
        (Step::Name(name), Value::M(map)) => {
            map.remove(name);
        }
        (Step::Index(at), Value::L(list)) => {
            if *at < list.len() {
                list.remove(*at);
            }
        }
        _ => return Err(BAD_PATH.into()),
    }
    Ok(())
}

/// Applies `update` to `item`. Every value is worked out from the item as
/// it was before, as the API does. Key attributes can't change.
pub fn apply(update: &Update, item: &mut Item, keys: &[&str]) -> Result<(), String> {
    for path in update.paths() {
        if let (Some(Step::Name(name)), 1) = (path.first(), path.len())
            && keys.contains(&name.as_str())
        {
            return Err(format!(
                "One or more parameter values were invalid: Cannot update attribute {name}. This attribute is part of the key"
            ));
        }
        if let Some(Step::Name(name)) = path.first()
            && keys.contains(&name.as_str())
        {
            return Err(format!(
                "Key attributes must be scalars; list random access '[]' and map lookup '.' are not allowed: Key: {name}"
            ));
        }
    }
    let before = item.clone();
    let values: Vec<Value> = update
        .set
        .iter()
        .map(|(_, value)| set_value(&before, value))
        .collect::<Result<_, _>>()?;
    for ((path, _), value) in update.set.iter().zip(values) {
        put_at(item, path, value)?;
    }
    // Later list elements first, so earlier indexes still mean what they
    // meant in the item as it was.
    let mut removes: Vec<&Path> = update.remove.iter().collect();
    removes.sort_by(|a, b| b.cmp(a));
    for path in removes {
        remove_at(item, path)?;
    }
    for (path, value) in &update.add {
        let current = place(item, path)?;
        let new = match (current.as_deref(), value) {
            (None, Value::N(_) | Value::Ss(_) | Value::Ns(_) | Value::Bs(_)) => value.clone(),
            (Some(Value::N(a)), Value::N(b)) => Value::N(a.add(b).ok_or("Number overflow. Attempting to store a number with magnitude larger than supported range")?),
            (Some(Value::Ss(a)), Value::Ss(b)) => Value::Ss(a.union(b).cloned().collect()),
            (Some(Value::Ns(a)), Value::Ns(b)) => Value::Ns(a.union(b).cloned().collect()),
            (Some(Value::Bs(a)), Value::Bs(b)) => Value::Bs(a.union(b).cloned().collect()),
            (Some(current), _) => return Err(wrong_type("ADD", current)),
            (None, other) => return Err(wrong_type("ADD", other)),
        };
        put_at(item, path, new)?;
    }
    for (path, value) in &update.delete {
        let Some(current) = place(item, path)? else {
            continue;
        };
        let empty = match (current, value) {
            (Value::Ss(a), Value::Ss(b)) => {
                a.retain(|x| !b.contains(x));
                a.is_empty()
            }
            (Value::Ns(a), Value::Ns(b)) => {
                a.retain(|x| !b.contains(x));
                a.is_empty()
            }
            (Value::Bs(a), Value::Bs(b)) => {
                a.retain(|x| !b.contains(x));
                a.is_empty()
            }
            (current, _) => return Err(wrong_type("DELETE", current)),
        };
        if empty {
            remove_at(item, path)?;
        }
    }
    Ok(())
}

/// What a projection keeps of an item. List elements keep their order,
/// without gaps.
pub fn project(item: &Item, paths: &[Path]) -> Item {
    enum Tree {
        Leaf(Value),
        Map(BTreeMap<String, Tree>),
        List(BTreeMap<usize, Tree>),
    }
    fn insert(tree: &mut Tree, steps: &[Step], value: &Value) {
        let Some((first, rest)) = steps.split_first() else {
            return;
        };
        let slot = match (first, tree) {
            (Step::Name(name), Tree::Map(map)) => {
                map.entry(name.clone()).or_insert_with(|| empty_for(rest))
            }
            (Step::Index(at), Tree::List(list)) => {
                list.entry(*at).or_insert_with(|| empty_for(rest))
            }
            // A path through something that isn't there, or overlapping
            // another: nothing more to keep.
            _ => return,
        };
        if rest.is_empty() {
            *slot = Tree::Leaf(value.clone());
        } else {
            insert(slot, rest, value);
        }
    }
    fn empty_for(rest: &[Step]) -> Tree {
        match rest.first() {
            Some(Step::Index(_)) => Tree::List(BTreeMap::new()),
            _ => Tree::Map(BTreeMap::new()),
        }
    }
    fn value_of(tree: Tree) -> Value {
        match tree {
            Tree::Leaf(value) => value,
            Tree::Map(map) => Value::M(map.into_iter().map(|(k, t)| (k, value_of(t))).collect()),
            Tree::List(list) => Value::L(list.into_values().map(value_of).collect()),
        }
    }
    let mut root = Tree::Map(BTreeMap::new());
    for path in paths {
        if let Some(value) = get(item, path) {
            insert(&mut root, path, value);
        }
    }
    match value_of(root) {
        Value::M(map) => map,
        _ => Item::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::expression::{self, Placeholders};
    use crate::tables::value::item_from_json;
    use serde_json::json;

    fn item(json: serde_json::Value) -> Item {
        item_from_json(json.as_object().unwrap()).unwrap()
    }

    fn places(values: serde_json::Value) -> Placeholders {
        let values = values
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), Value::from_json(v).unwrap()))
            .collect();
        Placeholders::new(Default::default(), values)
    }

    #[test]
    fn checks_conditions() {
        let it = item(json!({
            "n": {"N": "5"}, "s": {"S": "hello"}, "tags": {"SS": ["a", "b"]},
            "m": {"M": {"list": {"L": [{"N": "1"}, {"N": "2"}]}}},
        }));
        let p = places(
            json!({":three": {"N": "3"}, ":he": {"S": "he"}, ":a": {"S": "a"}, ":two": {"N": "2"}}),
        );
        let yes = |text: &str| holds(&expression::condition(text, &p).unwrap(), &it).unwrap();
        assert!(yes("n > :three"));
        assert!(yes("begins_with(s, :he)"));
        assert!(yes("contains(tags, :a)"));
        assert!(yes("m.list[1] = :two"));
        assert!(yes("size(s) > :three"));
        assert!(yes("n BETWEEN :three AND n"));
        assert!(yes("attribute_not_exists(missing) AND NOT (n < :three)"));
        assert!(yes("missing <> :three"));
        assert!(!yes("s > :three"));
        assert!(!yes("missing = :three"));
    }

    #[test]
    fn applies_updates_from_the_item_as_it_was() {
        let mut it = item(json!({
            "id": {"S": "1"}, "n": {"N": "5"}, "l": {"L": [{"N": "1"}, {"N": "2"}, {"N": "3"}]},
            "tags": {"SS": ["a", "b"]},
        }));
        let p = places(
            json!({":one": {"N": "1"}, ":more": {"L": [{"N": "4"}]}, ":a": {"SS": ["a"]}, ":z": {"SS": ["z"]}}),
        );
        let u = expression::update(
            "SET n = n + :one, copy = n, l = list_append(l, :more) REMOVE l[0] ADD tags :z, fresh :one DELETE tags2 :a",
            &p,
        );
        // l is in SET and REMOVE: the API refuses overlapping paths.
        assert!(u.is_err());
        let u = expression::update(
            "SET n = n + :one, copy = n REMOVE l[0], l[2] ADD tags :z, fresh :one DELETE tags2 :a",
            &p,
        )
        .unwrap();
        apply(&u, &mut it, &["id"]).unwrap();
        assert_eq!(it["n"], Value::from_json(&json!({"N": "6"})).unwrap());
        assert_eq!(it["copy"], Value::from_json(&json!({"N": "5"})).unwrap());
        assert_eq!(
            it["l"],
            Value::from_json(&json!({"L": [{"N": "2"}]})).unwrap()
        );
        assert_eq!(
            it["tags"],
            Value::from_json(&json!({"SS": ["a", "b", "z"]})).unwrap()
        );
        assert_eq!(it["fresh"], Value::from_json(&json!({"N": "1"})).unwrap());

        let key =
            expression::update("SET id = :one", &places(json!({":one": {"N": "1"}}))).unwrap();
        assert!(apply(&key, &mut it, &["id"]).is_err());
    }

    #[test]
    fn projects_nested_paths() {
        let it = item(json!({
            "a": {"S": "x"}, "b": {"S": "y"},
            "m": {"M": {"l": {"L": [{"N": "1"}, {"N": "2"}, {"N": "3"}]}, "o": {"S": "z"}}},
        }));
        let paths = expression::projection("a, m.l[2], m.l[0]", &Placeholders::none()).unwrap();
        let out = project(&it, &paths);
        assert_eq!(
            crate::tables::value::item_to_json(&out),
            json!({"a": {"S": "x"}, "m": {"M": {"l": {"L": [{"N": "1"}, {"N": "3"}]}}}})
        );
    }
}
