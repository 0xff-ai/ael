typedef struct Account { int cents; } Account;
int ledger_post(Account *acct, int delta);
