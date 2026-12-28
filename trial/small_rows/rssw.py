import sys,subprocess,resource
r=subprocess.run(sys.argv[1:]).returncode; print('RSS',resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss,file=sys.stderr); sys.exit(r)
