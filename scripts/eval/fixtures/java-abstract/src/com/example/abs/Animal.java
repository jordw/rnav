package com.example.abs;

public abstract class Animal {
    public abstract String speak();

    public String describe() {
        return "an animal that says " + speak();
    }
}
