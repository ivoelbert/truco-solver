(swapon --show | grep -q loop) || { dd if=/dev/zero of=/swapfile bs=1M count=4000 status=none; chmod 600 /swapfile; l=$(losetup -f) && losetup $l /swapfile && mkswap $l >/dev/null 2>&1 && swapon $l; } || echo "no swap"
export MALLOC_MMAP_THRESHOLD_=65536 MALLOC_TRIM_THRESHOLD_=131072
echo '== 12-15 FINE=0 OWN=2500'; env ABOVE=1e-7 OWNBY=2 CURIOSITY=5 FINE=0 OWN=2500 $BIN/examples/vary $WORK 12-15 500,1000,1500,2300 800 KIND=0,ITS=200
