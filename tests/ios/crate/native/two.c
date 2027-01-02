// Calls a function of another C library of the package, one of the crate's and one of the system's.
#include "two.h"

#include <stdlib.h>

int one(void);
int words_caught(void);

int two(void) { return abs(-one()) + 1 + words_caught(); }
