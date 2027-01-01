// Between the activity (MainActivity.java) and the library: Java's calls in, the two calls back. All but
// `wake` run on the app's first thread.
#include "touch.h"
#include <jni.h>
#include <pthread.h>

/* Velt's, in every library. */
int velt_start(void (*wake)(void *), void *context);
int64_t velt_run_ready(void);
/* The program's. */
void trial_touch(double x, double y);

static JavaVM *vm;
static jclass activity;
static jmethodID on_wake, on_colour;
static pthread_key_t attached;

static void detach(void *env) {
  (void)env;
  (*vm)->DetachCurrentThread(vm);
}

jint JNI_OnLoad(JavaVM *given, void *reserved) {
  (void)reserved;
  JNIEnv *env;
  vm = given;
  if ((*vm)->GetEnv(vm, (void **)&env, JNI_VERSION_1_6) != JNI_OK) return JNI_ERR;
  jclass found = (*env)->FindClass(env, "com/velt/trial/MainActivity");
  if (!found) return JNI_ERR;
  activity = (*env)->NewGlobalRef(env, found);
  on_wake = (*env)->GetStaticMethodID(env, activity, "wake", "()V");
  on_colour = (*env)->GetStaticMethodID(env, activity, "colour", "(I)V");
  if (!on_wake || !on_colour || pthread_key_create(&attached, detach)) return JNI_ERR;
  return JNI_VERSION_1_6;
}

/* This thread's environment: one of Velt's own is attached at its first wake, and let go at its end. */
static JNIEnv *env_here(void) {
  JNIEnv *env = 0;
  if ((*vm)->GetEnv(vm, (void **)&env, JNI_VERSION_1_6) == JNI_OK) return env;
  if ((*vm)->AttachCurrentThread(vm, &env, 0) != JNI_OK) return 0;
  pthread_setspecific(attached, env);
  return env;
}

static void wake(void *context) {
  (void)context;
  JNIEnv *env = env_here();
  if (env) (*env)->CallStaticVoidMethod(env, activity, on_wake);
}

void touch_show(uint32_t argb) {
  JNIEnv *env = env_here();
  if (env) (*env)->CallStaticVoidMethod(env, activity, on_colour, (jint)argb);
}

JNIEXPORT jint JNICALL Java_com_velt_trial_MainActivity_start(JNIEnv *env, jclass c) {
  (void)env, (void)c;
  return velt_start(wake, 0);
}
JNIEXPORT jlong JNICALL Java_com_velt_trial_MainActivity_runReady(JNIEnv *env, jclass c) {
  (void)env, (void)c;
  return velt_run_ready();
}
JNIEXPORT void JNICALL Java_com_velt_trial_MainActivity_touch(JNIEnv *env, jclass c, jfloat x, jfloat y) {
  (void)env, (void)c;
  trial_touch(x, y);
}
