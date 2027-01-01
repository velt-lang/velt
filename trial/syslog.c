// Which format texts the simulator's log can show: where the "%s" of a syslog call lies.
#include <stdlib.h>
#include <string.h>
#include <syslog.h>
#include <unistd.h>

__attribute__((section("__TEXT,__const"))) static const char in_const[] = "%s";
__attribute__((section("__DATA,__data"))) static char in_data[] = "%s";

int main(void) {
  char on_stack[3] = {'%', 's', 0};
  syslog(LOG_NOTICE, "%s", "TRY cstring");
  syslog(LOG_NOTICE, in_const, "TRY const");
  syslog(LOG_NOTICE, in_data, "TRY data");
  syslog(LOG_NOTICE, on_stack, "TRY stack");
  char *on_heap = strdup("%s");
  syslog(LOG_NOTICE, on_heap, "TRY heap");
  // The text itself as the format, its percent signs doubled, as a program without a format does.
  char *text = strdup("TRY text 100%% \xc3\xa9 end");
  syslog(LOG_NOTICE, text);
  // A long one of that kind, and the same buffer with another text after it.
  char *longer = malloc(1001);
  memset(longer, 'x', 1000);
  longer[1000] = 0;
  memcpy(longer, "TRY long ", 9);
  memcpy(longer + 996, "END", 4);
  syslog(LOG_ERR, longer);
  strcpy(longer, "TRY again");
  syslog(LOG_ERR, longer);
  strcpy(on_heap, "%s");
  syslog(LOG_ERR, on_heap, "TRY heap again");
  sleep(1);
  return 0;
}
