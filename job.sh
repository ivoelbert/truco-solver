#!/bin/bash
# job.sh K: runs jobs/K-x.sh and jobs/K-y.sh side by side with the code of branch
# experiment, and pushes what they print to branch job-out-K.
set -euo pipefail
k=$1; W=/workspace/job; mkdir -p $W; cd $W
export PATH=$HOME/.cargo/bin:$PATH MALLOC_MMAP_THRESHOLD_=65536 MALLOC_TRIM_THRESHOLD_=131072
R=https://github.com/ivoelbert/truco-solver
rm -rf code work out
git clone -q -b experiment $R code
git clone -q --depth 1 -b sweep-work $R work
(cd code && CARGO_TARGET_DIR=$W/target RUSTFLAGS="-C target-cpu=native" cargo build -q --release --bins --examples)
export BIN=$W/target/release WORK=$W/work
mkdir out
for h in x y; do
  if [ -f work/jobs/$k-$h.sh ]; then
    ( $([ -f work/jobs/$k-y.sh ] && echo taskset -c $([ $h = x ] && echo 0 || echo 1)) timeout 3300 bash work/jobs/$k-$h.sh > out/$k-$h.txt 2>&1 || echo "failed: $?" >> out/$k-$h.txt ) &
  fi
done
wait
cd out; git init -q -b job-out-$k; git config user.name ivoelbert
git config user.email 18490534+ivoelbert@users.noreply.github.com
git add -A; git commit -q -m "Results $k"; git remote add origin $R; git push -qf origin job-out-$k
echo "job finished"
