package com.example.mu;

public class B {
    public static String b1() {
        return Lib.tag("b1");
    }

    public static String b2() {
        return Lib.tag(Lib.tag("b2"));
    }
}
