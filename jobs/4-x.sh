w() { echo "== $*"; s=$1 t=$2 i=$3 l=$4; shift 4; env "$@" $BIN/examples/whole $WORK $s $t $i $l; }
w 27-26 400 100 900 FINE=0
w 14-28 400 100 700 FINE=0 SPREAD=0.1
