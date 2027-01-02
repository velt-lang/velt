"""phones.py <package.velt>: what velt/db/sqlite needs for phones: temporary files in memory on Android, whose
apps have no /tmp, and no loading of extensions, which the driver never asks for."""
import sys
path = sys.argv[1]
text = open(path).read()
mark = '          _POSIX_THREAD_SAFE_FUNCTIONS: "1",\n        },\n'
assert text.count(mark) == 1
more = '''        platforms: {
          android: { defines: { SQLITE_TEMP_STORE: "3", SQLITE_OMIT_LOAD_EXTENSION: "1" } },
          ios: { defines: { SQLITE_OMIT_LOAD_EXTENSION: "1" } },
        },
'''
open(path, "w").write(text.replace(mark, mark + more))
