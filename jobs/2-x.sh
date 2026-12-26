(swapon --show | grep -q loop) || { dd if=/dev/zero of=/swapfile bs=1M count=4000 status=none; chmod 600 /swapfile; l=$(losetup -f) && losetup $l /swapfile && mkswap $l >/dev/null 2>&1 && swapon $l; } || echo "no swap"
export MALLOC_MMAP_THRESHOLD_=65536 MALLOC_TRIM_THRESHOLD_=131072
echo '== 24-24 ABOVE=1e-7 KEY=0 OWN=2500 CURIOSITY=30 OWNBY=2'; env ABOVE=1e-7 KEY=0 OWN=2500 CURIOSITY=30 OWNBY=2 $BIN/examples/vary $WORK 24-24 800 420 KIND=1,ITS=200
echo '== 24-24 ABOVE=1e-7 KEY=0 OWN=4000 CURIOSITY=100 OWNBY=1'; env ABOVE=1e-7 KEY=0 OWN=4000 CURIOSITY=100 OWNBY=1 $BIN/examples/vary $WORK 24-24 800 420 KIND=1,ITS=200
