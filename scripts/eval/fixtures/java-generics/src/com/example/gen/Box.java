package com.example.gen;

/**
 * Generic class Box<T> exercising rename of:
 *  - the generic type itself (Box -> Container)
 *  - a generic method unwrap()
 *  - a static factory of()
 */
public class Box<T> {
    private final T inner;

    public Box(T inner) {
        this.inner = inner;
    }

    public T unwrap() {
        return inner;
    }

    public static <U> Box<U> of(U value) {
        return new Box<U>(value);
    }

    public <R> Box<R> map(java.util.function.Function<T, R> f) {
        return new Box<R>(f.apply(inner));
    }
}
