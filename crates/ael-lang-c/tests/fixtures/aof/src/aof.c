#include "include/aof.h"
struct InternalState { int x; };
static void helper(void) {}
int aof_append(int fd,
    const void *buf) { int local_var = 42; return local_var; }
void test_aof_roundtrip(void) {}
