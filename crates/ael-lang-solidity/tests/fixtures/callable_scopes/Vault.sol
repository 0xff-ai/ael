library Math { function add(uint x,uint y) internal pure returns(uint){return x+y;} }
contract Vault {
 using Math for uint;
 constructor(){ // @ael-label init
   owner=msg.sender;
 }
 modifier guard(){ /// @ael-label check
   require(msg.sender==owner,"// @ael-label decoy"); _;
 }
 receive() external payable { /* @ael-label receive */ }
 fallback() external payable { // @ael-label fallback
 }
 function deposit(uint x,uint y) external guard {
   // @ael-label entry
   string memory decoy="/* @ael-label fake */";
   uint sum=x.add(y);
   (uint a,uint b)=(sum,y);
   assembly { // @ael-label yul
     function plus(lhs,rhs) -> out { let tmp := add(lhs,rhs) out := tmp }
     result := plus(a,b)
   }
 }
}