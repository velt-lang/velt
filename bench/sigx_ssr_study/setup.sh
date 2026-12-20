# Node 22 (nodejs.org, checksum-verified) into $WORK, and npm sigx 1.0.2 for the Node baseline.
set -u
. "$(dirname "$0")/env.sh"
cd $D
if [ ! -x $D/node22/bin/node ]; then
  curl -fsSLO https://nodejs.org/dist/latest-v22.x/SHASUMS256.txt
  TB=$(grep -o 'node-v22[^ ]*-linux-x64.tar.xz' SHASUMS256.txt | head -1)
  curl -fsSLO https://nodejs.org/dist/latest-v22.x/$TB
  grep " $TB\$" SHASUMS256.txt | sha256sum -c - || exit 1
  mkdir -p node22 && tar -xJf $TB -C node22 --strip-components=1
fi
node --version
cd $ST/node-sigx && npm install --no-audit --no-fund --silent 2>&1 | tail -3
