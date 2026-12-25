c() { echo "== $*"; rm -rf d; mkdir d; cp $WORK/equity.bin d/; env "$@" $BIN/truco-solver sweep d --seconds 267 --only "${CHAIN:-12-16 12-15 12-14}" | sed -u /solved$/d; }
c TRUST=0.3
c SHRINK=1 TRUST=0.3
