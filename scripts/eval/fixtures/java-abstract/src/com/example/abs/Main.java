package com.example.abs;

public class Main {
    public static void main(String[] args) {
        Animal a = new Dog();
        Animal c = new Cat();
        Dog d = new Dog();
        System.out.println(a.describe());
        System.out.println(c.describe());
        System.out.println(d.fetch());
    }
}
