#!/bin/bash
# worker.sh K: works on strip K (0-11) of all 900 scores and pushes what is done to branch
# sweep-out-K. The solver runs on in the background between calls. Each call follows it for
# up to 50 minutes. Run it again until it says "all done".
set -uo pipefail
k=$1
W=/workspace/sweep-safe; mkdir -p $W/data/values; cd $W
export PATH=$HOME/.cargo/bin:$PATH MALLOC_MMAP_THRESHOLD_=65536 MALLOC_TRIM_THRESHOLD_=131072
R=https://github.com/ivoelbert/truco-solver
if [ ! -e ready ]; then
  rm -rf code work out
  git clone -q -b experiment $R code && git clone -q --depth 1 -b sweep-work $R work || exit 1
  (cd code && RUSTFLAGS="-C target-cpu=native" cargo build -q --release --bins) || exit 1
  cp code/target/release/truco-solver work/lists.txt . ; cp work/equity.bin data/
  git init -q -b sweep-out-$k out
  git -C out remote add origin $R
  git -C out config user.name ivoelbert
  git -C out config user.email 18490534+ivoelbert@users.noreply.github.com
  touch ready
fi
scores=$(sed -n "s/^$k //p" lists.txt)
missing() { for s in $scores; do [ -f data/$s.bin ] || echo $s; done; }
running() { [ -f pid ] && kill -0 $(cat pid) 2>/dev/null; }
share() {
  for s in $scores; do f=data/$s.bin
    if [ -f $f ] && [ ! -f out/$s.bin.gz ]; then
      gzip -9 -n -c $f > out/$s.bin.gz.part && mv out/$s.bin.gz.part out/$s.bin.gz
      echo "$s $(od -A n -t f4 -j 4 -N 4 $f | tr -d ' ')" >> out/values.txt
    fi
  done
  cp log.txt out/log.txt 2>/dev/null
  (cd out; git add -A; git diff --cached --quiet || git commit -q -m "More scores"; git push -qf origin sweep-out-$k)
  for i in $(seq 0 12); do
    [ $i = $k ] || { curl -fsS -m 20 https://raw.githubusercontent.com/ivoelbert/truco-solver/sweep-out-$i/values.txt -o part 2>/dev/null && grep -q -- - part && mv part data/values/$i.txt; }
  done
}
end=$((SECONDS + 50*60))
while :; do
  left=$(missing | wc -l)
  [ $left = 0 ] && break
  if ! running; then
    echo "started $(date -u +%T)" >> log.txt
    setsid nohup ./truco-solver sweep data --seconds 333 --only "$(echo $scores)" >> log.txt 2>&1 < /dev/null &
    echo $! > pid
  fi
  share 2>&1 | tail -2
  (( SECONDS > end )) && break
  sleep 240
done
share
tail -3 log.txt
if [ $left = 0 ]; then echo "all done"; else echo "$left scores left, solver running: $(running && echo yes || echo no), starts: $(grep -c started log.txt)"; fi
