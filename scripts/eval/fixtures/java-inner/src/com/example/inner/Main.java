package com.example.inner;

public class Main {
    public static void main(String[] args) {
        Outer.Inner inner = new Outer.Inner();
        System.out.println(inner.compute(5));

        Outer outer = new Outer();
        Outer.Helper h = outer.makeHelper();
        System.out.println(h.assist(7));
    }
}
