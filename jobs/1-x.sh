w() { echo "== $*"; s=$1 t=$2 i=$3 l=$4; shift 4; env "$@" $BIN/examples/whole $WORK $s $t $i $l; }
w 14-28 400 100 800 A=1
w 14-28 400 200 1200 A=1
