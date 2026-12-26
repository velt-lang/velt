Programs of reviews, kept for whoever goes on (work in progress, not for `main`).
- cost.velt <mode> <n> <loops>: build, rings, replace, lru, queue (cycle collector, large sets); cost_objects.velt: the same with object types, and json, deep, tmp.
- pause.velt <live nodes> <hang one every> <turns>: pauses over 4 ms.
- gen_cycles.py <from> <to> s|t: generated graph programs, t with tasks and Mutexes; output beside Node (replace the velt/mem import, Mutex, shared, spawn by plain ones).
- gen_spread.py <from> <to>: spreads of class instances (#6907), valid TypeScript, output beside Node.
