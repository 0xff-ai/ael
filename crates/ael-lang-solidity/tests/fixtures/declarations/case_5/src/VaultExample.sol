contract Vault is Base,I {struct Snapshot {uint timestamp;} enum State{Active,Frozen}
type Shares is uint256; event Withdrawn(address indexed user); error Insufficient();
constructor(address a) Base(a) {} receive() external payable {} fallback() external payable {}
function deposit(uint a) external override {total+=a;} function preview() public pure returns(uint){return 1;}
function debit() internal {} function secret() private pure {} function hook() internal override {}}