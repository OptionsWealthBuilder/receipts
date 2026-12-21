//! owb-receipts: public, checkable receipts for published trade calls.
//!
//! Each call a publication states is written as a fixed plain text (`canonical`), hashed into one Merkle root per
//! publication (`merkle`), and the root goes on Solana in one memo transaction (`memo`, `tx`), numbered and chained to
//! the publication's previous receipt (`chain`). Anyone with a call's text and its receipt can prove the call was
//! published before the transaction's block time (`verify`). Only fingerprints go on chain.

pub mod canonical;
pub mod chain;
pub mod drain;
pub mod keypair;
pub mod memo;
pub mod merkle;
pub mod rpc;
pub mod tx;
pub mod verify;

#[cfg(test)]
mod fixture_tests;
