namespace Demo;

public static class App {
    public static int Run() {
        var v = new Vec(3, 4);
        return v.Magnitude();
    }
    public static void Main() => System.Console.WriteLine(Run());
}
