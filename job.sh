#!/bin/bash
# job.sh K: runs jobs/K-x.sh with the code of branch experiment, and pushes what it
# prints to branch job-out-K, every few minutes and at the end.
set -euo pipefail
pkill -9 -x vary || true
k=$1; W=/workspace/job; mkdir -p $W; cd $W
export PATH=$HOME/.cargo/bin:$PATH MALLOC_MMAP_THRESHOLD_=65536 MALLOC_TRIM_THRESHOLD_=131072
R=https://github.com/ivoelbert/truco-solver
rm -rf code work out
git clone -q -b experiment $R code
git clone -q --depth 1 -b sweep-work $R work
(cd code && CARGO_TARGET_DIR=$W/target RUSTFLAGS="-C target-cpu=native" cargo build -q --release --bins --examples)
export BIN=$W/target/release WORK=$W/work
mkdir out; cd out; git init -q -b job-out-$k; git config user.name ivoelbert
git config user.email 18490534+ivoelbert@users.noreply.github.com; git remote add origin $R
push() { date -u +"%T $1" > state.txt; free -m | sed -n 2,3p >> state.txt; git add -A; git commit -q --allow-empty -m "Results $k"; git push -qf origin job-out-$k; }
( timeout 3400 bash ../work/jobs/$k-x.sh > $k-x.txt 2>&1 || echo "failed: $?" >> $k-x.txt ) &
job=$!
while kill -0 $job 2>/dev/null; do push running || true; for i in $(seq 48); do kill -0 $job 2>/dev/null && sleep 5; done || true; done
push finished
cat $k-x.txt
