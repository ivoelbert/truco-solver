(swapon --show | grep -q loop) || { dd if=/dev/zero of=/swapfile bs=1M count=4000 status=none; chmod 600 /swapfile; l=$(losetup -f) && losetup $l /swapfile && mkswap $l >/dev/null 2>&1 && swapon $l; } || echo "no swap"
export MALLOC_MMAP_THRESHOLD_=65536 MALLOC_TRIM_THRESHOLD_=131072
echo '== 12-15 ABOVE=1e-7 KEY=0 FINE=5 OWN=2000 CURIOSITY=30 OWNBY=1'; env ABOVE=1e-7 KEY=0 FINE=5 OWN=2000 CURIOSITY=30 OWNBY=1 $BIN/examples/vary $WORK 12-15 1400 900 KIND=1,ITS=200 KIND=2,ITS=200
