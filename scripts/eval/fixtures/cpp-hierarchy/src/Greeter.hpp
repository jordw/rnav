#ifndef GREETER_HPP
#define GREETER_HPP
#include <string>

class IGreeter {
public:
    virtual std::string greet() const = 0;
    virtual ~IGreeter() = default;
};

class Hi : public IGreeter {
public:
    std::string greet() const override;
    // helper computes a tag string used by callers
    std::string tag() const;
};

class Loud : public Hi {
public:
    std::string greet() const override;
};

#endif
