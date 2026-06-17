#include "Counter.hpp"

int Counter::value() const { return v; }
void Counter::increment() { v += 1; }
void Counter::decrement() { v -= 1; }
int Counter::doubled() const { return value() * 2; }
Counter Counter::make(int n) { Counter c; c.v = n; return c; }
