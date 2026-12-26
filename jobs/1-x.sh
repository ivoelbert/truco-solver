(swapon --show | grep -q loop) || { dd if=/dev/zero of=/swapfile bs=1M count=4000 status=none; chmod 600 /swapfile; l=$(losetup -f) && losetup $l /swapfile && mkswap $l >/dev/null 2>&1 && swapon $l; } || echo "no swap"
echo '== 27-26 CURIOSITY=1'; CURIOSITY=1 FINE=0 $BIN/examples/vary $WORK 27-26 600 400 KIND=1,ITS=200
echo '== 27-26 CURIOSITY=5'; CURIOSITY=5 FINE=0 $BIN/examples/vary $WORK 27-26 600 400 KIND=1,ITS=200
echo '== 27-26 CURIOSITY=30'; CURIOSITY=30 FINE=0 $BIN/examples/vary $WORK 27-26 600 400 KIND=1,ITS=200
