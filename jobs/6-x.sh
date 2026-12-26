(swapon --show | grep -q loop) || { dd if=/dev/zero of=/swapfile bs=1M count=4000 status=none; chmod 600 /swapfile; l=$(losetup -f) && losetup $l /swapfile && mkswap $l >/dev/null 2>&1 && swapon $l; } || echo "no swap"
echo '== 24-24 CURIOSITY=15'; CURIOSITY=15 FINE=0 $BIN/examples/vary $WORK 24-24 800 400 KIND=1,ITS=200
echo '== 24-24 CURIOSITY=60'; CURIOSITY=60 FINE=0 $BIN/examples/vary $WORK 24-24 800 400 KIND=1,ITS=200
