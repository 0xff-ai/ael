typedef struct redisServer redisServer;
extern struct redisServer server;
void setKey(int db, const char *key);
