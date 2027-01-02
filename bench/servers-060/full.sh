cd /root/r; export SIDES=a0,b0,n8 HOME=/root
NEW=n8 bash fresh.sh
for i in 1 2 3; do for w in 1 3; do
python3 rows.py rows 5 1 $w 64 all full$i
python3 rows.py rows 5 1 $w 1,1000 plaintext,json,page,post,ws full$i
done; done; echo TABLE DONE
