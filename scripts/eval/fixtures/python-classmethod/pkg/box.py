class Box:
    def __init__(self, n):
        self.n = n

    @classmethod
    def make(cls, n):
        return cls(n)

    @staticmethod
    def add(a, b):
        return a + b

    def value(self):
        return self.n