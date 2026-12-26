w() { echo "== $*"; s=$1 t=$2 i=$3 l=$4; shift 4; env "$@" $BIN/examples/whole $WORK $s $t $i $l; }
w 14-28 400 200 1100 LREFRESH=3e-5 LBRANCH=1e-5
w 14-28 400 200 900 LSLIP=0
