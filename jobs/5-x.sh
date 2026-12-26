w() { echo "== $*"; s=$1 t=$2 i=$3 l=$4; shift 4; env "$@" $BIN/examples/whole $WORK $s $t $i $l; }
w 27-26 200 200 1100 A=1
w 27-26 200 600 1400 A=1
