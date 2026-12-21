//! The shared fixture (`fixtures/canonical.json`): the same cases the TypeScript builder is held to, with hashes computed
//! independently. If either side drifts from v1, one of the two test suites goes red.

use crate::canonical::{canonical_text, parse_canonical, Call};
use crate::merkle::{leaf_hash, root, to_hex};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../fixtures/canonical.json")).unwrap()
}

fn call_of(v: &Value) -> Call {
    serde_json::from_value(v.clone()).unwrap()
}

#[test]
fn every_case_writes_the_expected_text_and_leaf() {
    let f = fixture();
    let cases = f["cases"].as_array().unwrap();
    assert!(cases.len() >= 3);
    for c in cases {
        let text = canonical_text(&call_of(&c["call"])).unwrap();
        assert_eq!(text, c["text"].as_str().unwrap(), "{}", c["name"]);
        assert_eq!(to_hex(&leaf_hash(&text)), c["leaf"].as_str().unwrap(), "{}", c["name"]);
        assert!(parse_canonical(&text).is_some());
    }
}

#[test]
fn every_refused_case_is_refused() {
    for c in fixture()["refused"].as_array().unwrap() {
        assert!(canonical_text(&call_of(&c["call"])).is_err(), "{}", c["name"]);
    }
}

#[test]
fn every_tree_has_the_expected_root() {
    for t in fixture()["trees"].as_array().unwrap() {
        let leaves: Vec<_> = t["texts"].as_array().unwrap().iter().map(|x| leaf_hash(x.as_str().unwrap())).collect();
        assert_eq!(to_hex(&root(&leaves).unwrap()), t["root"].as_str().unwrap(), "count {}", t["count"]);
    }
}
