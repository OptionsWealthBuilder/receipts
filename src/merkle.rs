//! ONE ROOT PER PUBLICATION. Each call's canonical text is a leaf; the root goes on chain, and a proof shows one call
//! was in it without showing the others.
//!
//! - leaf = SHA-256(0x00 ‖ text), node = SHA-256(0x01 ‖ left ‖ right): a leaf can never pass for a node.
//! - An odd node at a level is carried up unchanged (never paired with itself, which lets two different lists share a
//!   root).
//! - One call: the root is its leaf. No calls: no root, and no transaction.

use sha2::{Digest, Sha256};

pub type Hash = [u8; 32];

pub fn leaf_hash(text: &str) -> Hash {
    let mut h = Sha256::new();
    h.update([0u8]);
    h.update(text.as_bytes());
    h.finalize().into()
}

pub fn node_hash(left: &Hash, right: &Hash) -> Hash {
    let mut h = Sha256::new();
    h.update([1u8]);
    h.update(left);
    h.update(right);
    h.finalize().into()
}

fn next_level(level: &[Hash]) -> Vec<Hash> {
    level.chunks(2).map(|p| if p.len() == 2 { node_hash(&p[0], &p[1]) } else { p[0] }).collect()
}

/// The root over these leaves, in order; `None` for none.
pub fn root(leaves: &[Hash]) -> Option<Hash> {
    if leaves.is_empty() {
        return None;
    }
    let mut level = leaves.to_vec();
    while level.len() > 1 {
        level = next_level(&level);
    }
    Some(level[0])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub sibling: Hash,
    /// The sibling sits on the LEFT of the running hash.
    pub sibling_left: bool,
}

/// The path from leaf `index` to the root; `None` when there is no such leaf.
pub fn proof(leaves: &[Hash], index: usize) -> Option<Vec<Step>> {
    if index >= leaves.len() {
        return None;
    }
    let mut steps = Vec::new();
    let mut level = leaves.to_vec();
    let mut i = index;
    while level.len() > 1 {
        let pair = i ^ 1;
        if pair < level.len() {
            steps.push(Step { sibling: level[pair], sibling_left: pair < i });
        }
        level = next_level(&level);
        i /= 2;
    }
    Some(steps)
}

pub fn verify(leaf: &Hash, steps: &[Step], expected_root: &Hash) -> bool {
    let mut h = *leaf;
    for s in steps {
        h = if s.sibling_left { node_hash(&s.sibling, &h) } else { node_hash(&h, &s.sibling) };
    }
    &h == expected_root
}

pub fn to_hex(h: &Hash) -> String {
    h.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_hex(s: &str) -> Option<Hash> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaves(n: usize) -> Vec<Hash> {
        (0..n).map(|i| leaf_hash(&format!("call {i}"))).collect()
    }

    #[test]
    fn no_calls_no_root() {
        assert_eq!(root(&[]), None);
        assert_eq!(proof(&[], 0), None);
    }

    #[test]
    fn one_call_is_its_own_root_with_an_empty_proof() {
        let l = leaves(1);
        assert_eq!(root(&l), Some(l[0]));
        assert_eq!(proof(&l, 0), Some(vec![]));
        assert!(verify(&l[0], &[], &l[0]));
    }

    #[test]
    fn every_leaf_proves_for_every_count_odd_and_even() {
        for n in 1..=17 {
            let l = leaves(n);
            let r = root(&l).unwrap();
            for i in 0..n {
                let p = proof(&l, i).unwrap();
                assert!(verify(&l[i], &p, &r), "n={n} i={i}");
            }
            assert_eq!(proof(&l, n), None);
        }
    }

    #[test]
    fn three_leaves_carry_the_odd_one_up() {
        let l = leaves(3);
        assert_eq!(root(&l).unwrap(), node_hash(&node_hash(&l[0], &l[1]), &l[2]));
    }

    #[test]
    fn duplicating_the_last_call_changes_the_root() {
        let mut l = leaves(3);
        let r3 = root(&l).unwrap();
        l.push(l[2]);
        assert_ne!(root(&l).unwrap(), r3);
    }

    #[test]
    fn a_wrong_leaf_or_a_wrong_root_fails() {
        let l = leaves(5);
        let r = root(&l).unwrap();
        let p = proof(&l, 2).unwrap();
        assert!(!verify(&leaf_hash("not a call"), &p, &r));
        assert!(!verify(&l[2], &p, &leaf_hash("root")));
        assert!(!verify(&l[3], &p, &r));
    }

    #[test]
    fn a_leaf_is_not_a_node() {
        let l = leaves(2);
        let mut joined = vec![1u8];
        joined.extend_from_slice(&l[0]);
        joined.extend_from_slice(&l[1]);
        // The node's own preimage, hashed as a leaf, is a different hash.
        assert_ne!(leaf_hash(std::str::from_utf8(&joined).unwrap_or("x")), node_hash(&l[0], &l[1]));
    }

    #[test]
    fn hex_round_trips() {
        let h = leaf_hash("x");
        assert_eq!(from_hex(&to_hex(&h)), Some(h));
        assert_eq!(from_hex("zz"), None);
    }
}
