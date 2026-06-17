class A:
    def greet(self):
        return "A"


class B:
    def greet(self):
        return "B"


class C(A, B):
    def greet(self):
        # MRO: C -> A -> B -> object
        return super().greet() + "+C"