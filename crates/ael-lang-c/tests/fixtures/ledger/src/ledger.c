#include "../include/ledger.h"
#include <stdint.h>

static int clamp_zero(int v) { return v < 0 ? 0 : v; }

int ledger_post(Account *acct, int delta) {
    /* @ael-label apply_delta */
    acct->cents = clamp_zero(acct->cents + delta);
    return acct->cents;
}
