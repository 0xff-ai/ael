contract Token {
event Transfer(address indexed from,address to,uint amount);
event Transfer(address to,uint amount);
function transfer(address to, uint256 amount) external returns (bool) {
 emit Transfer(msg.sender,to,amount);
 return true;
}
function transfer(address to) external returns (bool) {
 emit Transfer(to,1);
 return true;
}
}