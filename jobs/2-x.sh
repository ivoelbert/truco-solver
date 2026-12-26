w() { echo "== $*"; s=$1 t=$2 i=$3 l=$4; shift 4; env "$@" $BIN/examples/whole $WORK $s $t $i $l; }
w 24-24 1300 100 1300 FINE=3
