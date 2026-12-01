// The live test's GPU oracle: a Metal compute load with a known duty cycle, `gpu_load <busy_ms> <period_ms> <seconds>`
// (built with swiftc by tests/agent/test_agent.py). Each command buffer is sized to keep the GPU busy ~busy_ms; one starts
// every period_ms.
// Prints {"calibrated": loop count} once, then one JSON line per command buffer: {"s": gpuStartTime, "e": gpuEndTime}
// (seconds on the mach_absolute_time base, the same clock as Python's time.monotonic on macOS), then {"done": true}.
import Foundation
import Metal
import QuartzCore

let args = CommandLine.arguments
let busyMs = Double(args[1])!, periodMs = Double(args[2])!, seconds = Double(args[3])!
let dev = MTLCreateSystemDefaultDevice()!
let src = """
#include <metal_stdlib>
using namespace metal;
kernel void spin(device float *o [[buffer(0)]], constant uint &n [[buffer(1)]], uint i [[thread_position_in_grid]]) {
    float x = float(i);
    for (uint k = 0; k < n; k++) { x = fma(x, 1.0000001, 0.5); }
    o[i] = x;
}
"""
let lib = try! dev.makeLibrary(source: src, options: nil)
let pso = try! dev.makeComputePipelineState(function: lib.makeFunction(name: "spin")!)
let q = dev.makeCommandQueue()!
let threads = 1 << 20
let out = dev.makeBuffer(length: threads * 4, options: .storageModePrivate)!

func run(_ n: UInt32) -> (Double, Double) {
    var n = n
    let cb = q.makeCommandBuffer()!
    let enc = cb.makeComputeCommandEncoder()!
    enc.setComputePipelineState(pso)
    enc.setBuffer(out, offset: 0, index: 0)
    enc.setBytes(&n, length: 4, index: 1)
    enc.dispatchThreads(MTLSize(width: threads, height: 1, depth: 1), threadsPerThreadgroup: MTLSize(width: 256, height: 1, depth: 1))
    enc.endEncoding()
    cb.commit()
    cb.waitUntilCompleted()
    return (cb.gpuStartTime, cb.gpuEndTime)
}

// calibrate: loop count for one ~busy_ms command buffer
var n: UInt32 = 256
while true {
    let (s, e) = run(n)
    if e - s >= busyMs / 1000 * 0.5 { n = UInt32(Double(n) * busyMs / 1000 / (e - s)); break }
    n *= 2
}
print("{\"calibrated\": \(n), \"now\": \(CACurrentMediaTime())}")
fflush(stdout)
let end = CACurrentMediaTime() + seconds
while CACurrentMediaTime() < end {
    let t0 = CACurrentMediaTime()
    let (s, e) = run(n)
    print("{\"s\": \(s), \"e\": \(e)}")
    fflush(stdout)
    let rest = periodMs / 1000 - (CACurrentMediaTime() - t0)
    if rest > 0 { Thread.sleep(forTimeInterval: rest) }
}
print("{\"done\": true}")
