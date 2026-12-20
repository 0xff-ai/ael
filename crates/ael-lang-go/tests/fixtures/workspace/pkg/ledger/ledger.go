package ledger

type Account struct {
	Balance int
}

func (a *Account) Credit(amount int) int {
	// @ael-label credit
	a.Balance += amount
	return a.Balance
}
