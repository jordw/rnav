namespace Demo;

public class Counter {
    private int v = 0;
    public int Tally { get; set; }
    public int Value() => v;
    public static Counter Make() => new Counter();
}
