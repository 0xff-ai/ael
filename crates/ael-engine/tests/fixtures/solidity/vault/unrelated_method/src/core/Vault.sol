interface IVault { function deposit(uint256 n) external; }
contract Vault is IVault {
    address owner;
    event Deposit(uint256 n);
    modifier onlyOwner() { require(msg.sender==owner); _; }
    function deposit(uint256 n) external override onlyOwner { emit Deposit(n); }
    function setAdmin(address a) external { owner = a; }
    function deposit() external { emit Deposit(1); }
    function _debit(uint256 n) internal {}
    function _secret() private pure {}
}