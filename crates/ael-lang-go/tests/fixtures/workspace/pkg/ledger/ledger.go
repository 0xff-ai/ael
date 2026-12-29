package ledger

type Account struct {
	Balance int
}

func (a *Account) Credit(amount int) int {
	a.Balance += amount
	return a.Balance
}
