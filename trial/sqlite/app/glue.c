// Java's call in: the library's whole life on the calling thread, its first.
#include <jni.h>
#include <stdint.h>
#include <stdlib.h>
#include <unistd.h>

int velt_start(void (*wake)(void *), void *context);
int64_t velt_run_ready(void);
int velt_end(void);
int lib_done(void);

JNIEXPORT jint JNICALL Java_com_velt_trial_MainActivity_run(JNIEnv *env, jclass c, jstring dir, jboolean bare) {
  (void)c;
  const char *at = (*env)->GetStringUTFChars(env, dir, 0);
  setenv("SQL_DIR", at, 1);
  (*env)->ReleaseStringUTFChars(env, dir, at);
  if (bare) unsetenv("TMPDIR");
  int why = velt_start(0, 0);
  if (why) return 1000 + why;
  while (!lib_done()) {
    velt_run_ready();
    usleep(1000);
  }
  return velt_end();
}
