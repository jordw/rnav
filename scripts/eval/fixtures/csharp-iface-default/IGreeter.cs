namespace Demo;

public interface IGreeter {
    string Name();
    string Greet() => "hello, " + Name();
}

public class Hi : IGreeter {
    public string Name() => "world";
}
