struct redisServer { int port; };
struct redisServer server;
static void helper(void);
static void helper(void) {}
void setKey(int db, const char *key) { (void)db; (void)key; }
