package main

import (
	"os"
	"runtime/pprof"
)

// MINI_PROFILE=file records a CPU profile, for -pgo.
func profile() func() {
	p := os.Getenv("MINI_PROFILE")
	if p == "" {
		return func() {}
	}
	f, _ := os.Create(p)
	pprof.StartCPUProfile(f)
	return func() { pprof.StopCPUProfile(); f.Close() }
}
