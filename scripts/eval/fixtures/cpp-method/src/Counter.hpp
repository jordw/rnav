#ifndef COUNTER_HPP
#define COUNTER_HPP

class Counter {
public:
    int value() const;
    void increment();
    void decrement();
    int doubled() const;
    static Counter make(int n);
private:
    int v = 0;
};

#endif
