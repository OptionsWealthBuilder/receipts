# owb-receipts

Public, checkable receipts for published trade calls.

Each show publishes calls: on a date, about an underlying, IF something happens, THEN something follows, and the trade.
`owb-receipts` writes each call as a fixed plain text and hashes it with SHA-256. It builds one Merkle root per
publication and sends **one Solana memo transaction per publication**. The memo holds the root, the publication, its
sequence number and the previous receipt's signature. Receipts are numbered and chained, so a missing one shows as a gap.

Anyone with a call's text and its receipt can prove the call was in that publication, and that the chain saw it by
the transaction's block time. They can do this without seeing the publication's other calls.

**Only fingerprints go on chain.** These never do:
- account figures, balances or position sizes;
- fills, or trade and order ids;
- names.

## The canonical text (v1)

```text
OWB call v1
date: 2026-12-18
publication: Trade of the Day
underlying: SPY
if: opened at the show (bullish)
then: take profit at 50%; stop: manage at 2x the credit received
trade: Put credit spread: SELL PUT 595 2027-01-15; BUY PUT 590 2027-01-15
```

- Each field is trimmed, and every run of whitespace becomes one space.
- The underlying is upper-cased. There is no other case folding and no Unicode normalization.
- Lines end in LF, and the text ends in one LF. Encoding is UTF-8.
- Leg quantities are not part of a call.
- A change of format is a new version line, never an edit of v1.

`fixtures/canonical.json` holds the cases with independently computed hashes. Any implementation should reproduce
them; the TypeScript builder in the app is tested against the same file.

## The tree

- leaf = SHA-256(`0x00` ‖ text)
- node = SHA-256(`0x01` ‖ left ‖ right)
- An odd node at a level is carried up unchanged. It is never paired with itself.
- One call: the root is its leaf.
- No calls: no root and **no transaction**.

## The memo

```text
OWB receipt v1|pub=totd|seq=12|root=<64 hex>|prev=<base58 signature of receipt 11>
```

- Receipt 1 has `prev=-`.
- The transaction has one instruction to the SPL Memo program (`MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr`), signed
  by the payer. It is built by hand (`src/tx.rs`): no Solana SDK.

## Commands

```text
owb-receipts drain                                  send what is queued (the timer runs this)
owb-receipts verify <call.txt> <receipt.json> [--offline]
owb-receipts chain <publication>                    check the filed receipts for gaps and broken links
owb-receipts address                                print the payer's address
```

`verify` checks:
- the call's text is canonical;
- the receipt's leaves make its root, and the call's leaf proves into it;
- the memo matches the receipt.

Online, it also reads the transaction and prints its block time.

## How it runs

1. **The pipeline queues the calls.** After each show publishes, the pipeline step
   (`services/owb-video/pipeline/receipts.mjs`) writes `/var/lib/owb-receipts/pending/<publication>-<date>.json`
   (the calls' canonical texts) and stops. It never touches a key or a network, and never fails a show.
2. **The timer sends them.** `owb-receipts.timer` runs `drain` every 15 minutes. Each queued file becomes one
   transaction, in order, per publication.
   - **Before sending:** a transaction's signature is recorded as in flight.
   - **On the next tick, it is checked against the chain:**
     - landed: it is filed;
     - refused, or expired without landing: it is sent again under the same number.
   - A number is never spent twice.
3. **Filing.** Receipts are filed under `/var/lib/owb-receipts/<cluster>/receipts/<publication>/<seq>.json`.

**Safety checks:**
- The RPC URL's genesis hash must match `OWB_RECEIPTS`. A devnet setting cannot send to mainnet by a pasted URL.
- This build refuses `OWB_RECEIPTS=mainnet` (`MAINNET_ENABLED` in `src/main.rs`).

## Configuration

| | |
|---|---|
| `OWB_RECEIPTS` | `devnet` or `mainnet`; anything else, or unset, is off. The pipeline step and the sender each read it. |
| `OWB_RECEIPTS_RPC_URL` | a hosted RPC endpoint for that cluster |
| `OWB_RECEIPTS_KEYPAIR` | the payer key, a Solana CLI keypair file, mode 600 (default `/etc/owb-data/solana-receipts.json`) |
| `OWB_RECEIPTS_DIR` | the queue and the filed receipts (default `/var/lib/owb-receipts`) |

**A key never goes in the repository.** The tests make a throwaway key in memory. `.gitignore` ignores keypair files,
and the pre-push scan (`scripts/id-scan.mjs`) refuses a keypair array or a base58 secret in a diff.

## Devnet setup (by hand, once)

1. Build and install:
   ```sh
   cargo build --release      # or cross-compile for the box
   sudo ./install.sh          # installs the timer; does NOT enable it
   ```
2. Make the payer key **on the box**, never anywhere else:
   ```sh
   solana-keygen new --no-bip39-passphrase -o /etc/owb-data/solana-receipts.json
   ```
   Then set it to mode 600, owned by `owbreceipts`. A second run of `install.sh` sets both.
3. Get devnet SOL. Devnet only: this is free test SOL, never real.
   ```sh
   owb-receipts address
   solana airdrop 1 <address> --url devnet
   ```
   `faucet.solana.com` also works. The airdrop is a manual step, never part of the code path.
4. Turn it on:
   - `/etc/owb-data/receipts.env`: `OWB_RECEIPTS=devnet` and `OWB_RECEIPTS_RPC_URL=<a devnet endpoint>`.
   - `/etc/owb-data/brief.env`: `OWB_RECEIPTS=devnet`, which turns on the pipeline step.
   - Then run `systemctl enable --now owb-receipts.timer`.

## License

MIT, see `LICENSE`.
