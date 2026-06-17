namespace Demo;

public struct Vec {
    public int X;
    public int Y;
    public Vec(int x, int y) { X = x; Y = y; }
    public int Magnitude() => X * X + Y * Y;
}
