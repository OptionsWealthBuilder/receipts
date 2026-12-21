#!/usr/bin/env bash
# Installs owb-receipts on owb-data from a staged directory (the binary and the unit files). Run as root. It installs
# the timer and does NOT enable it: turning receipts on is a decision (README, "Turning it on").
set -euo pipefail
SRC="$(cd "$(dirname "$0")" && pwd)"

id owbreceipts >/dev/null 2>&1 || useradd --system --no-create-home --shell /usr/sbin/nologin owbreceipts
# The queue: owbreceipts owns it; the show user (group owbbrief) may write pending files and nothing else.
install -d -m 0750 -o owbreceipts -g owbreceipts /var/lib/owb-receipts
install -d -m 2770 -o owbreceipts -g owbbrief /var/lib/owb-receipts/pending
setfacl -m u:owbbrief:x /var/lib/owb-receipts 2>/dev/null || chmod 0751 /var/lib/owb-receipts

install -d -m 0755 /srv/owb-receipts
install -m 0755 "$SRC/owb-receipts" /srv/owb-receipts/owb-receipts.new
mv /srv/owb-receipts/owb-receipts.new /srv/owb-receipts/owb-receipts

[ -f /etc/owb-data/receipts.env ] || install -m 0600 -o root -g root /dev/null /etc/owb-data/receipts.env
for v in OWB_RECEIPTS OWB_RECEIPTS_RPC_URL; do
  grep -q "^$v=" /etc/owb-data/receipts.env || echo "note: $v is not set in /etc/owb-data/receipts.env"
done
if [ -f /etc/owb-data/solana-receipts.json ]; then
  chown owbreceipts:owbreceipts /etc/owb-data/solana-receipts.json
  chmod 0600 /etc/owb-data/solana-receipts.json
else
  echo "note: no payer key yet (/etc/owb-data/solana-receipts.json); README, 'Devnet setup'"
fi

install -m 0644 "$SRC/owb-receipts.service" "$SRC/owb-receipts.timer" /etc/systemd/system/
systemctl daemon-reload
echo "installed; the timer is NOT enabled (systemctl enable --now owb-receipts.timer, after the README's checks)"
