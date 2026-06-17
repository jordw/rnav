package com.example.gen;

public class Main {
    public static void main(String[] args) {
        Box<Integer> b = new Box<Integer>(7);
        Box<String> s = Box.of("hi");
        Box<Integer> mapped = b.map(x -> x + 1);
        System.out.println(b.unwrap());
        System.out.println(s.unwrap());
        System.out.println(mapped.unwrap());
    }
}
