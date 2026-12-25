c() { echo "== $*"; rm -rf d; mkdir d; cp $WORK/equity.bin d/; env "$@" $BIN/truco-solver sweep d --seconds 267 --only "${CHAIN:-12-16 12-15 12-14}" | sed -u /solved$/d; }
c BRANCH=1e-4 REFRESH=2e-4
c BRANCH=1e-4 REFRESH=5e-5
