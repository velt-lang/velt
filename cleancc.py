# deletes my own one-off build caches /tmp/cc.*
import glob,shutil,os
for d in glob.glob('/tmp/cc.*'):
    assert os.path.realpath(d)==d and d.startswith('/tmp/cc.')
    shutil.rmtree(d,ignore_errors=True)
