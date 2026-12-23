#include "vm.h"
#pragma STDC FP_CONTRACT OFF
typedef double __attribute__((may_alias)) nd;
#define N(x) (*(nd*)&(x))
#define A r[i->a]
#define B r[i->b]
#define C r[i->c]
#define K ((int64_t)i->k)
#ifdef TAIL
typedef int (*H)(const Ins *restrict i, int64_t *restrict r, Vm *restrict m, uint64_t steps);
static const H T[];
#define OP(n) static int n##_(const Ins *restrict i, int64_t *restrict r, Vm *restrict m, uint64_t steps)
#define GO(p) do { i = (p); __attribute__((musttail)) return T[i->op](i, r, m, steps); } while (0)
#define NEXT GO(i + 1)
#define BAD return 0
#else
#define OP(n) n##_:
#define GO(p) do { i = (p); goto *T[i->op]; } while (0)
#define NEXT GO(i + 1)
#define BAD return 0
int NAME(Vm *m, uint64_t start) {
  static const void *T[] = { &&CONSTI_, &&ADDI_, &&ADDIK_, &&MULIK_, &&REMIK_, &&JGEIK_, &&JGEI_, &&JLEI_, &&CALL_, &&RET_, &&LOOP_, &&GET_, &&GETAT_, &&SET_, &&SETAT_, &&PUSH_, &&CONSTN_, &&ADDN_, &&MULN_, &&TONUM_, &&SCALEN_, &&MULADDN_ };
  const Ins *i = m->code + start; int64_t *r = m->top - 16384; uint64_t steps = 0; m->fp = m->frames;
  goto *T[i->op];
#endif
OP(CONSTI) { A = K; NEXT; }
OP(CONSTN) { N(A) = m->nums[i->k]; NEXT; }
OP(ADDI) { int64_t s; if (__builtin_add_overflow(B, C, &s)) BAD; A = s; NEXT; }
OP(ADDIK) { int64_t s; if (__builtin_add_overflow(B, K, &s)) BAD; A = s; NEXT; }
OP(MULIK) { int64_t s; if (__builtin_mul_overflow(B, K, &s)) BAD; A = s; NEXT; }
OP(REMIK) { int64_t x = B; if ((uint64_t)x <= 4294967295u) A = (uint32_t)x % (uint32_t)i->k; else { x %= K; A = x < 0 ? x + K : x; } NEXT; }
OP(ADDN) { N(A) = N(B) + N(C); NEXT; }
OP(MULN) { N(A) = N(B) * N(C); NEXT; }
OP(TONUM) { N(A) = (double)B; NEXT; }
OP(SCALEN) { N(A) = (double)B * N(C); NEXT; }
OP(MULADDN) { N(A) = N(A) * N(B) + N(C); NEXT; }
OP(JGEIK) { if (A >= i->c) GO(m->code + i->k); NEXT; }
OP(JGEI) { if (A >= B) GO(m->code + i->k); NEXT; }
OP(JLEI) { if (A <= B) GO(m->code + i->k); NEXT; }
OP(CALL) { steps++; *m->fp++ = (Back){ i + 1, r }; r += i->b; if (r > m->top - 256) BAD; GO(m->code + i->k); }
OP(RET) { int64_t v = A; r[0] = v; if (m->fp == m->frames) { m->out = v; return 1; } Back f = *--m->fp; r = f.r; GO(f.pc); }
OP(LOOP) { if (++steps > 100000000) BAD; int64_t n = A + 1; A = n; if (n < B) GO(m->code + i->k); NEXT; }
OP(GET) { List *l = &m->lists[B]; uint64_t n = C; if (n >= l->len) BAD; A = l->p[n]; NEXT; }
OP(GETAT) { List *l = &m->lists[B]; uint64_t n = C + K; if (n >= l->len) BAD; A = l->p[n]; NEXT; }
OP(SET) { List *l = &m->lists[A]; uint64_t n = B; if (n >= l->len) BAD; l->p[n] = C; NEXT; }
OP(SETAT) { List *l = &m->lists[A]; uint64_t n = B + K; if (n >= l->len) BAD; l->p[n] = C; NEXT; }
OP(PUSH) { List *l = &m->lists[A]; l->p[l->len++] = B; NEXT; }
#ifdef TAIL
static const H T[] = { CONSTI_, ADDI_, ADDIK_, MULIK_, REMIK_, JGEIK_, JGEI_, JLEI_, CALL_, RET_, LOOP_, GET_, GETAT_, SET_, SETAT_, PUSH_, CONSTN_, ADDN_, MULN_, TONUM_, SCALEN_, MULADDN_ };
int NAME(Vm *m, uint64_t start) { m->fp = m->frames; const Ins *i = m->code + start; return T[i->op](i, m->top - 16384, m, 0); }
#else
}
#endif
