# Servers under load against v0.6.0 (worker c1021, cloud-9093e221; 2 Jan 2027, 04:25Z)
## READ FIRST: at full load (two load programs, server of 2 workers on 2 cores, so that the server is the limit)
| | v0.6.0 | batch 54 | CPU us a request or message |
|---|---|---|---|
| WebSocket echo, 1,000 connections | 156,606/s | 262,761/s | 12.90 -> 7.68 |
| WebSocket echo, 64 | 204,459/s | 252,498/s | 9.76 -> 7.91 |
| /plaintext, 64 | 96,540/s | 247,202/s | 10.91 -> 8.44 |
| JSON, 64 | 87,478/s | 220,154/s | 11.84 -> 9.30 |
| TLS /plaintext, 64 | 70,948/s | 155,593/s | 14.83 -> 13.15 |
| new TLS connections | 5,487/s | 7,782/s | 196 -> 178 |
(4 to 5 rounds of 2 s, medians. The rows with 3 workers below have ONE load program, which is full in most of them: read CPU there. Part-load cost of WebSocket: #8529.)
Found beside the table: a loop of Map lookups inside RwLock.read took 269 ms on batch 54 against 152 on v0.6.0 (1 thread): #8534 mends it (156).

v0.6.0: release archive, commit 3282544, its install.sh. Batch 54: 1bec447f88 by scripts/package.sh, installed the same. Programs: one server with all routes (bench), examples shop-api and todo-api in 54's text, http-server as a git package of each side's own commit. The copy is v0.6.0's binaries again. All copied at one time. 15 rounds of 1 s, new servers each round, sides in a new random order for each row. Medians; in brackets 95 % of the median of the per-round differences. wrk 4.1 with one thread (WebSocket: a C program) on core 3, server on cores 0 to n-1 of 4 (no more than 3 workers fit). Every answer has the same bytes on all sides; no failed request. "generator busy" near 100 %: the load program is the limit, so read CPU a request, not requests a second.
| row | workers | conns | v0.6.0 req/s | copy req/s | batch 54 req/s | v0.6.0 CPU us | copy CPU | batch 54 CPU | p99 us a0/b0/n8 | generator busy |
|---|---|---|---|---|---|---|---|---|---|---|
| file | 1 | 64 | 19,437 | +0.3 % (-2.2 to +1.5) | +15.8 % (+15.1 to +17.8) | 50.94 | +0.1 % (-1.4 to +2.0) | -14.0 % (-14.6 to -13.3) | 8150/8230/3910 | 18/19/30 % |
| json | 1 | 1 | 26,962 | +0.3 % (-0.5 to +0.8) | +8.7 % (+7.9 to +13.6) | 22.16 | -0.2 % (-1.4 to +1.4) | -16.3 % (-17.3 to -15.1) | 67/63/58 | 48/48/52 % |
| json | 1 | 64 | 98,672 | -0.8 % (-3.1 to +0.7) | +63.3 % (+61.7 to +65.7) | 9.94 | +0.1 % (-1.4 to +2.0) | -39.4 % (-39.8 to -37.8) | 831/870/460 | 68/68/93 % |
| json | 1 | 1000 | 50,310 | +2.7 % (-1.0 to +4.9) | +128.9 % (+116.3 to +131.7) | 18.69 | -1.8 % (-6.6 to +1.2) | -55.8 % (-58.6 to -54.2) | 21990/21600/9720 | 52/52/80 % |
| new | 1 | 64 | 34,344 | +2.3 % (-3.9 to +7.9) | +15.6 % (+8.9 to +27.0) | 27.75 | -1.3 % (-8.0 to +4.7) | -27.6 % (-31.6 to -24.8) | 105240/96120/1460 | 86/84/97 % |
| page | 1 | 1 | 15,521 | -0.5 % (-2.1 to +0.5) | +18.5 % (+17.5 to +21.2) | 47.80 | +0.6 % (-2.1 to +2.0) | -23.4 % (-24.5 to -22.5) | 97/105/82 | 31/30/36 % |
| page | 1 | 64 | 22,206 | -0.6 % (-1.8 to +0.6) | +34.0 % (+33.0 to +39.1) | 43.94 | -0.1 % (-0.4 to +1.0) | -25.1 % (-27.6 to -24.7) | 3170/3120/2310 | 28/27/36 % |
| page | 1 | 1000 | 17,698 | +2.6 % (-0.9 to +7.3) | +41.1 % (+38.3 to +42.3) | 52.22 | -1.2 % (-4.0 to +1.1) | -30.0 % (-31.2 to -28.7) | 52780/53870/37920 | 26/26/36 % |
| page-const | 1 | 64 | 24,724 | +0.1 % (-0.8 to +1.8) | +32.8 % (+27.2 to +36.4) | 39.93 | -0.0 % (-0.9 to +0.1) | -24.8 % (-25.7 to -24.2) | 2830/2870/2120 | 30/30/39 % |
| plaintext | 1 | 1 | 27,342 | +0.1 % (-0.6 to +0.6) | +8.1 % (+7.7 to +9.2) | 21.81 | +0.0 % (-1.2 to +0.3) | -16.3 % (-17.1 to -15.9) | 65/62/58 | 48/48/52 % |
| plaintext | 1 | 64 | 107,913 | +1.0 % (-1.3 to +4.3) | +62.9 % (+61.4 to +66.1) | 9.19 | -0.7 % (-2.6 to +1.3) | -39.1 % (-40.3 to -37.3) | 870/829/426 | 71/71/96 % |
| plaintext | 1 | 1000 | 80,360 | -3.7 % (-17.0 to +5.3) | +66.9 % (+2.8 to +80.0) | 11.25 | +1.1 % (-5.4 to +15.8) | -41.2 % (-46.1 to -33.7) | 97350/96840/7480 | 64/60/89 % |
| post | 1 | 1 | 25,796 | +0.0 % (-0.3 to +2.4) | +8.4 % (+7.5 to +10.9) | 24.10 | -0.1 % (-2.1 to +1.1) | -16.1 % (-19.7 to -15.6) | 71/72/60 | 45/46/50 % |
| post | 1 | 64 | 59,003 | +0.7 % (+0.1 to +4.3) | +88.4 % (+85.2 to +94.7) | 16.54 | -0.7 % (-3.1 to +0.3) | -46.6 % (-47.8 to -46.2) | 1380/1300/793 | 52/54/74 % |
| post | 1 | 1000 | 42,484 | +1.3 % (-1.4 to +2.3) | +68.1 % (+58.0 to +72.8) | 22.36 | -0.1 % (-4.5 to +1.6) | -42.2 % (-45.2 to -37.0) | 24750/25450/17610 | 46/46/62 % |
| shop-list | 1 | 64 | 3,191 | -0.5 % (-1.7 to +1.3) | +16.0 % (+12.7 to +18.9) | 309.88 | -0.0 % (-1.5 to +2.0) | -13.6 % (-15.7 to -12.8) | 22840/21340/19510 | 8/8/9 % |
| shop-product | 1 | 64 | 26,406 | +0.8 % (-2.1 to +5.3) | -4.7 % (-14.8 to +0.1) | 37.34 | -0.2 % (-3.3 to +2.0) | +5.5 % (-0.3 to +17.3) | 3030/3110/2820 | 29/29/27 % |
| tls | 1 | 64 | 84,550 | -1.9 % (-2.5 to +3.0) | +43.0 % (+35.9 to +47.3) | 11.34 | -0.0 % (-3.7 to +2.4) | -30.8 % (-31.9 to -29.5) | 2150/2580/1260 | 80/81/96 % |
| tls-new | 1 | 64 | 3,216 | +0.0 % (-0.5 to +1.0) | +13.8 % (+12.8 to +16.3) | 190.11 | -1.0 % (-3.7 to +0.7) | -16.0 % (-17.5 to -15.5) | 14440/14280/10050 | 99/98/98 % |
| todo-list | 1 | 64 | 41,111 | +0.7 % (-1.8 to +1.4) | +35.8 % (+32.9 to +43.3) | 23.95 | -0.4 % (-1.3 to +0.8) | -26.5 % (-27.7 to -25.4) | 1780/1980/1310 | 41/41/51 % |
| ws | 1 | 1 | 32,088 | -0.2 % (-1.6 to +0.3) | +6.2 % (+5.1 to +6.9) | 17.82 | +0.9 % (-0.9 to +1.6) | -9.2 % (-9.6 to -8.1) | 54/55/48 | 47/48/50 % |
| ws | 1 | 64 | 130,369 | -0.4 % (-1.8 to +1.5) | +55.6 % (+53.5 to +61.3) | 7.68 | +0.5 % (-1.3 to +1.9) | -36.8 % (-41.7 to -35.7) | 1759/1781/404 | 64/64/87 % |
| ws | 1 | 1000 | 79,252 | -3.7 % (-8.3 to -0.9) | +81.6 % (+79.2 to +91.6) | 13.21 | +4.0 % (+0.7 to +8.6) | -46.0 % (-48.4 to -44.8) | 73216/72813/8896 | 48/46/73 % |
| file | 3 | 64 | 16,599 | -0.1 % (-3.0 to +0.5) | +125.5 % (+122.3 to +127.5) | 89.89 | -0.9 % (-1.5 to +0.4) | -14.7 % (-16.3 to -13.3) | 27430/28090/3450 | 18/18/43 % |
| json | 3 | 1 | 27,641 | +0.0 % (-0.2 to +1.4) | +5.2 % (+3.5 to +6.1) | 22.84 | +0.1 % (-2.0 to +0.8) | -13.5 % (-15.1 to -12.9) | 62/61/59 | 48/48/51 % |
| json | 3 | 64 | 98,506 | +0.7 % (-2.2 to +7.3) | +26.9 % (+23.8 to +33.0) | 10.07 | +0.2 % (-7.7 to +2.1) | -6.8 % (-8.8 to -4.2) | 880/870/512 | 68/68/98 % |
| json | 3 | 1000 | 55,401 | -2.8 % (-5.7 to +7.1) | +111.2 % (+75.3 to +122.4) | 17.70 | +2.0 % (-7.1 to +4.6) | -43.1 % (-47.6 to -39.4) | 20650/19590/7200 | 54/54/94 % |
| new | 3 | 64 | 30,843 | -0.9 % (-8.3 to +4.1) | -1.0 % (-2.7 to +2.1) | 33.27 | +0.3 % (-0.8 to +4.5) | -5.2 % (-5.8 to -2.6) | 1910/3940/1520 | 97/96/97 % |
| page | 3 | 1 | 15,821 | -1.0 % (-1.3 to -0.1) | +16.5 % (+15.1 to +17.0) | 48.43 | +1.2 % (+0.3 to +2.6) | -22.0 % (-22.6 to -20.8) | 93/102/81 | 31/30/35 % |
| page | 3 | 64 | 22,722 | +0.4 % (-3.3 to +1.9) | +361.5 % (+339.8 to +372.3) | 44.03 | -0.2 % (-1.0 to +2.6) | -36.3 % (-38.3 to -33.0) | 3110/3000/1070 | 27/28/81 % |
| page | 3 | 1000 | 18,681 | +0.1 % (-4.1 to +3.8) | +473.2 % (+456.1 to +478.0) | 51.71 | -0.1 % (-1.5 to +3.3) | -49.3 % (-50.2 to -47.7) | 50650/51570/9910 | 28/27/89 % |
| page-const | 3 | 64 | 24,937 | +0.3 % (-0.9 to +1.8) | -1.8 % (-3.9 to +1.6) | 40.22 | -1.1 % (-1.4 to +0.2) | +9.6 % (+7.8 to +10.4) | 2960/2920/7760 | 30/30/29 % |
| plaintext | 3 | 1 | 27,800 | +0.4 % (-0.5 to +1.6) | +4.2 % (+3.8 to +5.0) | 22.34 | -0.5 % (-0.8 to +0.4) | -13.4 % (-13.6 to -13.0) | 61/61/58 | 49/49/51 % |
| plaintext | 3 | 64 | 109,946 | -5.2 % (-10.6 to -2.8) | +12.3 % (+7.4 to +19.4) | 9.02 | +4.9 % (-0.4 to +12.1) | -2.1 % (-4.5 to +5.1) | 1000/1010/523 | 74/71/98 % |
| plaintext | 3 | 1000 | 81,287 | +3.6 % (-3.1 to +11.4) | +23.5 % (+15.9 to +34.0) | 11.99 | -2.7 % (-8.5 to +3.1) | -15.8 % (-17.4 to -10.6) | 101750/96650/8010 | 64/64/93 % |
| post | 3 | 1 | 25,858 | +0.2 % (-1.1 to +1.7) | +6.0 % (+4.3 to +8.0) | 24.71 | -0.3 % (-0.7 to +0.3) | -14.4 % (-16.0 to -13.9) | 66/66/61 | 46/46/49 % |
| post | 3 | 64 | 59,205 | -3.7 % (-7.8 to -2.1) | +109.4 % (+106.2 to +126.7) | 16.82 | +3.0 % (+1.4 to +7.9) | -35.9 % (-37.2 to -34.2) | 1600/1610/524 | 52/51/98 % |
| post | 3 | 1000 | 42,847 | +1.6 % (-1.3 to +4.1) | +209.4 % (+198.4 to +236.6) | 22.28 | +0.4 % (-3.3 to +1.0) | -50.6 % (-53.9 to -49.3) | 23160/22830/6450 | 47/47/94 % |
| shop-list | 3 | 64 | 3,316 | -0.3 % (-1.7 to +2.2) | +12.7 % (+10.1 to +15.2) | 301.07 | -0.2 % (-1.1 to +2.0) | +156.5 % (+154.6 to +159.2) | 20560/21050/31650 | 8/8/9 % |
| shop-product | 3 | 64 | 26,310 | +1.1 % (-0.5 to +11.1) | +38.0 % (+37.1 to +44.3) | 38.30 | -1.9 % (-8.1 to +2.2) | +110.3 % (+99.3 to +116.6) | 4660/4320/4390 | 28/28/37 % |
| tls | 3 | 64 | 89,373 | -0.4 % (-4.3 to +4.1) | -5.0 % (-11.8 to -3.5) | 10.92 | +0.2 % (-3.7 to +3.3) | +21.3 % (+16.4 to +24.7) | 2530/3070/3070 | 83/83/98 % |
| tls-new | 3 | 64 | 3,207 | -0.7 % (-2.8 to +3.4) | +0.4 % (-0.6 to +2.6) | 193.10 | +0.7 % (-3.5 to +4.1) | +26.7 % (+24.8 to +28.7) | 14390/14400/14050 | 98/99/98 % |
| todo-list | 3 | 64 | 40,320 | -1.1 % (-1.9 to +3.0) | +138.9 % (+121.6 to +156.7) | 24.82 | +1.0 % (+0.1 to +2.2) | -3.2 % (-6.1 to -0.1) | 2340/2210/1290 | 41/40/68 % |
| ws | 3 | 1 | 32,699 | +0.4 % (-1.1 to +1.5) | +1.8 % (+0.8 to +2.7) | 18.56 | -0.1 % (-1.7 to +1.5) | -5.9 % (-6.2 to -4.9) | 52/52/52 | 48/48/49 % |
| ws | 3 | 64 | 235,226 | -5.0 % (-9.7 to +4.6) | -26.7 % (-32.5 to -19.8) | 6.96 | -4.1 % (-27.3 to +4.4) | +4.3 % (-0.5 to +5.6) | 541/575/696 | 99/99/99 % |
| ws | 3 | 1000 | 252,707 | -7.8 % (-16.5 to +0.3) | -52.6 % (-53.7 to -51.5) | 7.75 | +3.2 % (-1.2 to +4.4) | +27.4 % (+24.9 to +28.7) | 4862/5475/9351 | 96/96/96 % |

## Result
Faster or equal in every row with 1 worker. With 3 workers four rows look slower:
1. WebSocket, 3 workers: NOT the server. The one load program is full (96 %) and decides. With two load programs and 2 workers batch 54 serves 262,761 messages/s of 1,000 connections against 156,606 (CPU 7.68 against 12.90 us), 252,498 against 204,459 with 64. Why one load program does less against batch 54: each worker now has its own connections and sleeps when it has answered them (0.57 context switches a message, v0.6.0 0.02); a send to a sleeping worker wakes it, and on a virtual machine the sender pays that. At the same asked rate (3 workers, 1,000 connections, 10 rounds):
```
asked 60000 a0 got 59999/s CPU us 11.08 p50 21 p99 71
asked 60000 b0 got 60000/s CPU us 11.18 p50 21 p99 61
asked 60000 n8 got 59999/s CPU us 11.56 p50 28 p99 141
asked 110000 a0 got 109999/s CPU us 8.38 p50 18 p99 186
asked 110000 b0 got 109999/s CPU us 8.51 p50 19 p99 377
asked 110000 n8 got 109998/s CPU us 9.56 p50 36 p99 426
asked 150000 a0 got 149998/s CPU us 7.63 p50 29 p99 535
asked 150000 b0 got 149998/s CPU us 7.30 p50 28 p99 939
asked 150000 n8 got 124214/s CPU us 8.85 p50 131807 p99 257036
```
   So at part load batch 54 takes 4 to 14 % more CPU a message and the slowest answers are later. Spinning before the sleep would hide it and burn cores on every idle server: not done.
2. TLS, 3 workers: the same. 2 workers and two load programs: 155,593/s against 70,948 (CPU 13.15 against 14.83 us), new connections 7,782 against 5,487 (178 against 196 us). v0.6.0 ran all TLS and HTTP handlers on one core.
   Also so: /plaintext 247,202 against 96,540, JSON 220,154 against 87,478.
3. shop-api, 3 workers: the lock of a store that holds a Record. #8510 (CPU 88 -> 12 us). #8534 lets readers in at once (stores whose record type no literal makes; #8519 for the rest).
4. page from a constant list, 3 workers: still under the module lock, CPU +9.6 %: the list is made by a function that pushes. Program given to cloud-a3c7fcf3.
Scripts: branch claude/servers-060-wip, bench/servers-060.
For who works on std's strings: strEquals, strHash and strCompare are known to velt_opt and the LLVM backend by their plain symbol; a version with a suffix (_R, _K for RwLock's read mode) is a call for each comparison (#8534). Ports of test servers below 32768, else they clash with the load program's own. (velt/crew is full, so these two stand here.)
