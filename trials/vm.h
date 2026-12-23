#include <stdint.h>
#include <stddef.h>
enum { CONSTI, ADDI, ADDIK, MULIK, REMIK, JGEIK, JGEI, JLEI, CALL, RET, LOOP, GET, GETAT, SET, SETAT, PUSH, CONSTN, ADDN, MULN, TONUM, SCALEN, MULADDN };
typedef struct { uint8_t op, a, b, c; int32_t k; } Ins;
typedef struct { int64_t *p; uint64_t len; } List;
typedef struct { const Ins *pc; int64_t *r; } Back;
typedef struct { const Ins *code; int64_t *top; List *lists; const double *nums; Back *frames; Back *fp; uint64_t steps; int64_t out; } Vm;
