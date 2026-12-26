(swapon --show | grep -q loop) || { dd if=/dev/zero of=/swapfile bs=1M count=4000 status=none; chmod 600 /swapfile; l=$(losetup -f) && losetup $l /swapfile && mkswap $l >/dev/null 2>&1 && swapon $l; } || echo "no swap"
export MALLOC_MMAP_THRESHOLD_=65536 MALLOC_TRIM_THRESHOLD_=131072
echo '== 12-15 FINE=0 CURIOSITY=5 ABOVE=1e-7 KEY=0 OWN=400'; env FINE=0 CURIOSITY=5 ABOVE=1e-7 KEY=0 OWN=400 $BIN/examples/vary $WORK 12-15 1000 420 KIND=1,ITS=200
echo '== 12-15 FINE=0 CURIOSITY=5 ABOVE=1e-7 KEY=0 OWN=2500 CURIOSITY=30'; env FINE=0 CURIOSITY=5 ABOVE=1e-7 KEY=0 OWN=2500 CURIOSITY=30 $BIN/examples/vary $WORK 12-15 1000 420 KIND=1,ITS=200
