package com.example.sh;

public class Lib {
    public static int compute(int x) {
        return x + 100;
    }

    public static int useLocal(int x) {
        // local variable named `compute` shadows the static method name.
        int compute = x * 3;
        return compute + 1;
    }
}
