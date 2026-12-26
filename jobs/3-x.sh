w() { echo "== $*"; s=$1 t=$2 i=$3 l=$4; shift 4; env "$@" $BIN/examples/whole $WORK $s $t $i $l; }
w 27-26 400 100 900 FINE=1
w 27-26 400 100 900 FINE=2
