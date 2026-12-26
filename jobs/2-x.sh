w() { echo "== $*"; s=$1 t=$2 i=$3 l=$4; shift 4; env "$@" $BIN/examples/whole $WORK $s $t $i $l; }
w 14-28 400 100 700 STAY=0.25
w 14-28 400 100 700 STAY=0.75
