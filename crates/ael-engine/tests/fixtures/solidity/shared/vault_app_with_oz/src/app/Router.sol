// router


import '@openzeppelin/contracts/token/ERC20/ERC20.sol';
import '@core/Vault.sol';
contract Router { function run(Vault v) external { v.deposit(); } }