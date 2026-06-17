import Foundation

let sem = DispatchSemaphore(value: 0)
var result = 0
Task {
    result = await run()
    sem.signal()
}
sem.wait()
print(result)
