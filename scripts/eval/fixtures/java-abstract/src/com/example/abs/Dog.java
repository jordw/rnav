package com.example.abs;

public class Dog extends Animal {
    @Override
    public String speak() {
        return "woof";
    }

    public String fetch() {
        return "fetched";
    }
}
