pub trait Service {
 type Item: Send;
 const SIZE: usize = 1;
 fn handle(&self, x: u8) -> u32;
 fn count() -> u32 { 1 }
}
