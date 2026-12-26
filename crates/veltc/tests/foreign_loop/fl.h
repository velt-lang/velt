#include <stdint.h>

int32_t fl_init(void);
void fl_quit(void);
int64_t fl_run(int32_t extra_fd);
int32_t fl_modal_fd(void);
int64_t fl_run_modal(void);
int64_t fl_modal_turns(void);
int32_t fl_wait_for(int32_t (*ready)(void *context), void *context);
void fl_nap(void);
void fl_quit_modal(void);
int64_t fl_run_ready_now(void);
int32_t fl_post_from_thread(int32_t n);
int32_t fl_call_from_thread(int32_t n);
int32_t fl_run_ready_from_thread(void);
void *fl_wake_fn(void);
void *fl_wake_context(void);
