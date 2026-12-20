global using System;
using CoreAlias = Game.Core;
using static Game.MathOps;
namespace Game.Core {
 public interface ITilePainter { void Paint(); }
 public class TileMap : ITilePainter {
  public const int MaxTiles=64;
  public static int SharedCount;
  private int hidden;
  [Fact] public void Paint_applies_tiles() {}
  public void Paint() {}
  public struct Cell { public const byte Empty=0; }
 }
 internal class Hidden {}
}
namespace Game.World {
 public record struct Tile(int X,int Y);
 public record Layer(string Name);
 public delegate void PaintHandler();
}
