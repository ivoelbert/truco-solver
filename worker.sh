#!/bin/bash
# worker.sh K: solves part K (0-6) of all 900 scores for up to 50 minutes and pushes what
# is done to branch sweep-out-K. Run it again until it says "all done".
set -euo pipefail
k=$1
W=/workspace/sweep-full; mkdir -p $W/data; cd $W
export PATH=$HOME/.cargo/bin:$PATH MALLOC_MMAP_THRESHOLD_=65536 MALLOC_TRIM_THRESHOLD_=131072
R=https://github.com/ivoelbert/truco-solver
if [ ! -d work ]; then
  git clone -q $R code
  (cd code && RUSTFLAGS="-C target-cpu=native" cargo build -q --release --bins)
  git init -q -b sweep-out-$k out
  git -C out remote add origin $R
  git -C out config user.name ivoelbert
  git -C out config user.email 18490534+ivoelbert@users.noreply.github.com
  git -C out commit -q --allow-empty -m "Sweep part $k"
  git -C out push -q -f origin sweep-out-$k
  git clone -q -b sweep-work $R work
  cp work/equity.bin data/
fi
bin=$PWD/code/target/release/truco-solver
half() { sed -n "s/^$k$1 //p" work/lists.txt; }
missing() { for s in $(half $1); do [ -f data/$s.bin ] || echo $s; done; }
end=$((SECONDS + 50*60))
# One process per half, so that running out of memory in one does not stop the other.
for h in x y; do (
  while todo=$(missing $h); [ -n "$todo" ] && (( (left = (end - SECONDS) / 60) > 3 )); do
    OMP=1 taskset -c $([ $h = x ] && echo 0 || echo 1) $bin sweep data --seconds 120 --minutes $left --only "$(echo $todo)" >> log-$h.txt 2>&1 || echo restarted >> log-$h.txt
  done ) &
done
wait
for f in data/*-*.bin; do g=out/$(basename $f).gz; [ -f $g ] || gzip -9 -n -c $f > $g; done
cat log-x.txt log-y.txt > out/log-$k.txt
cd out; git add -A; git diff --cached --quiet || git commit -q -m "More scores"; git push -q origin sweep-out-$k; cd ..
n=$( (missing x; missing y) | wc -l)
echo "restarts: $(cat log-*.txt | grep -c restarted || true)"
if [ $n = 0 ]; then echo "all done"; (cd out && git commit -q --allow-empty -m "All done" && git push -q origin sweep-out-$k); else echo "$n scores left"; fi
