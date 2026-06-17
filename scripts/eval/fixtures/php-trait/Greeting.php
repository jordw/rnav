<?php
trait Greeting {
    public function hello(): string { return "hi"; }
}

class English {
    use Greeting;
}

class Spanish {
    use Greeting;
}
