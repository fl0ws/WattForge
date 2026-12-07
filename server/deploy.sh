#!/bin/sh
# Deploy the WattForge server to the home Docker host (ssh alias `dockerhost`): copies the server,
# the website and the fonts into ~/docker/wattforge/src and rebuilds the container. Data
# (~/docker/wattforge/data) is untouched. Public: https://wattforge.bricksandbytes.dk
set -e
cd "$(dirname "$0")/.."
python3 server/test_wfserver.py >/dev/null 2>&1 || { echo "server tests fail: not deploying"; exit 1; }
ssh -o BatchMode=yes dockerhost 'mkdir -p ~/docker/wattforge/src/server ~/docker/wattforge/src/editor ~/docker/wattforge/src/design/fonts'
rsync -rlp server/wfserver.py server/Dockerfile dockerhost:docker/wattforge/src/server/
rsync -rlp --delete --exclude fonts --exclude '*.test.mjs' editor/ dockerhost:docker/wattforge/src/editor/
rsync -rlp design/fonts/*.ttf dockerhost:docker/wattforge/src/design/fonts/
ssh -o BatchMode=yes dockerhost 'cd ~/docker/wattforge && docker compose up -d --build 2>&1 | tail -1'
sleep 3
curl -s -m 15 https://wattforge.bricksandbytes.dk/api/info && echo
