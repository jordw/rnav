class final {
  int a;
};
struct final : Base {};
struct final x;
class final;
struct final * p;
class C {
  void f() final {}
  void g() const final;
};
struct final