namespace Demo;

public class Service {
    public int Compute(int x) => x * 2;
    public int A() => Compute(1) + Compute(2);
    public int B() => this.Compute(3) + Compute(4);
    public int C() {
        var r = Compute(5);
        return r + this.Compute(6);
    }
    public int Total() => A() + B() + C();
    public static void Main() => System.Console.WriteLine(new Service().Total());
}
