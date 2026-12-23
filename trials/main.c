// Runs the same small interpreter in C, Zig and Rust. Blood's safe version is native.blood; raw.blood uses
// pointers and exports run_blood with the same shape. On Linux:
//   zig build-obj z.zig -O ReleaseFast -mcpu=x86_64_v2 -femit-bin=z.o
//   rustc --edition 2021 --crate-type=staticlib --crate-name rvm -C opt-level=3 -C panic=abort -C target-cpu=x86-64-v2 r.rs -o librvm.a
//   zig cc -O3 -march=x86_64_v2 -DNAME=run_goto -c c.c -o cg.o
//   zig cc -O3 -march=x86_64_v2 -DTAIL -DNAME=run_tail -c c.c -o ct.o
//   zig cc -O2 main.c cg.o ct.o z.o librvm.a -lunwind -o m
#include "vm.h"
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
int run_goto(Vm*, uint64_t); int run_tail(Vm*, uint64_t); int run_zig(Vm*, uint64_t); int run_rust(Vm*, uint64_t);
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1e6 + t.tv_nsec / 1e3; }
static int cmp(const void *a, const void *b) { double x = *(double*)a, y = *(double*)b; return (x > y) - (x < y); }
int main(void) {
  static const Ins code[] = {
    {JGEIK,0,0,2,2},{RET,0},{ADDIK,1,0,0,-1},{CALL,0,1,0,0},{ADDIK,2,0,0,-2},{CALL,0,2,0,0},{ADDI,1,1,2},{RET,1},
    {CONSTI,1},{CONSTI,2},{JGEI,2,0,0,14},{REMIK,3,2,0,7},{ADDI,1,1,3},{LOOP,2,0,0,11},{RET,1},
    {CONSTI,1,0,0,400},{CONSTI,2,0,0,399},{CONSTI,3},{MULIK,5,3,0,7919},{REMIK,5,5,0,1009},{PUSH,0,5},{LOOP,3,1,0,18},{CONSTI,3},{CONSTI,4},
    {GET,5,0,4},{GETAT,6,0,4,1},{JLEI,5,6,0,29},{SET,0,4,6},{SETAT,0,4,5,1},{LOOP,4,2,0,24},{LOOP,3,1,0,23},{RET,5},
    {CONSTN,1,0,0,0},{CONSTI,2},{CONSTN,5,0,0,1},{CONSTN,6,0,0,2},{TONUM,3,2},{MULN,3,3,6},{MULN,1,1,5},{ADDN,1,1,3},{LOOP,2,0,0,36},{RET,1},
    {CONSTN,1,0,0,0},{CONSTI,2},{CONSTN,5,0,0,1},{CONSTN,6,0,0,2},{SCALEN,3,2,6},{MULADDN,1,5,3},{LOOP,2,0,0,46},{RET,1} };
  static const double nums[] = {0.0, 0.999, 0.5};
  struct { const char *n; int at; int64_t arg; } jobs[] = {{"calls",0,27},{"loop",8,1000000},{"sort",15,0},{"decimals",32,1000000},{"decimals-joined",42,1000000}};
  struct { const char *n; int (*f)(Vm*, uint64_t); } vms[] = {{"c-goto",run_goto},{"c-tail",run_tail},{"zig",run_zig},{"rust",run_rust}};
  int64_t *regs = calloc(16384, 8), *items = calloc(1024, 8); Back *frames = calloc(20000, sizeof(Back)); List lists[1] = {{items, 0}};
  for (int j = 0; j < 5; j++) { int64_t want = 0; for (int v = 0; v < 4; v++) { double ts[101];
    Vm m = { code, regs + 16384, lists, nums, frames, frames, 0, 0 };
    for (int n = 0; n < 101; n++) { lists[0].len = 0; regs[0] = jobs[j].arg; double t = now(); if (!vms[v].f(&m, jobs[j].at)) { printf("FAIL %s %s\n", vms[v].n, jobs[j].n); return 1; } ts[n] = now() - t; }
    if (v == 0) want = m.out; else if (m.out != want) { printf("WRONG %s %s\n", vms[v].n, jobs[j].n); return 1; }
    if (j == 2) for (int q = 1; q < 400; q++) if (items[q-1] > items[q]) { printf("UNSORTED %s\n", vms[v].n); return 1; }
    qsort(ts, 101, sizeof(double), cmp); printf("%s %s %.1f\n", vms[v].n, jobs[j].n, ts[50]); } }
}
