#ifndef AOF_H
#define AOF_H
#include <stdint.h>
#include "storage/wal.h"
#define AOF_MAX_BATCH 128
typedef struct AofEntry { uint64_t seq; } AofEntry;
typedef struct { int fd; } AofHandle;
enum AofMode { AOF_SYNC, AOF_ASYNC };
union AofValue { int i; double d; };
extern const int AOF_VERSION;
extern int aof_global_fd;
int aof_open(const char *path);
static inline int aof_is_open(int fd) { return fd >= 0; }
int *(*aof_callback(int kind))[4];
#endif
