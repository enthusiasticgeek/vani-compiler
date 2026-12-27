"""Python reference semantics for vani's i64_* built-ins.

Each function takes Python ints and returns the expected printed value
(int or bool), or the string "TRAP" when vani must trap (exit 3), or None
when the case is not pinned down by the reference. A result that does not
fit i64 traps unless the built-in is documented to saturate.
"""
LO, HI = -(1 << 63), (1 << 63) - 1
M64 = (1 << 64) - 1


def fit(v):
    return v if LO <= v <= HI else "TRAP"


def sat(v):
    return max(LO, min(HI, v))


def s64(u):
    u &= M64
    return u - (1 << 64) if u >> 63 else u


def u64(v):
    return v & M64


def trunc_div(a, b):
    q = abs(a) // abs(b)
    return q if (a < 0) == (b < 0) else -q


def is_prime(n):
    if n < 2:
        return False
    for p in (2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37):
        if n % p == 0:
            return n == p
    d, s = n - 1, 0
    while d % 2 == 0:
        d //= 2
        s += 1
    for a in (2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37):
        x = pow(a, d, n)
        if x in (1, n - 1):
            continue
        for _ in range(s - 1):
            x = x * x % n
            if x == n - 1:
                break
        else:
            return False
    return True


def _rho(n):
    import math
    if n % 2 == 0:
        return 2
    c = 1
    while True:
        x = y = 2
        d = 1
        while d == 1:
            x = (x * x + c) % n
            y = (y * y + c) % n
            y = (y * y + c) % n
            d = math.gcd(abs(x - y), n)
        if d != n:
            return d
        c += 1


def factor(n):
    f, p = {}, 2
    while p <= 1000 and p * p <= n:
        while n % p == 0:
            f[p] = f.get(p, 0) + 1
            n //= p
        p += 1
    st = [n] if n > 1 else []
    while st:
        v = st.pop()
        if is_prime(v):
            f[v] = f.get(v, 0) + 1
        else:
            d = _rho(v)
            st += [d, v // d]
    return f


def isqrt(n):
    import math
    return 0 if n < 0 else math.isqrt(n)


def icbrt(m):
    lo, hi = 0, 2097152
    while lo < hi:
        mid = (lo + hi + 1) // 2
        if mid ** 3 <= m:
            lo = mid
        else:
            hi = mid - 1
    return lo


def fact_sat(n):
    if n < 0:
        return 0
    if n > 20:
        return HI
    r = 1
    for i in range(2, n + 1):
        r *= i
    return r


def fib_sat(n):
    if n < 0:
        return 0
    a, b = 0, 1
    for _ in range(n):
        a, b = b, a + b
        if a > HI:
            return HI
    return a


def binom_sat(n, k):
    if k < 0 or n < 0 or k > n:
        return 0
    if n > 10 ** 6 and 0 < k < n:
        return None  # too large to compute exactly here
    from math import comb
    return sat(comb(n, k))


def perm_sat(n, k):
    if k < 0 or n < 0 or k > n:
        return 0
    r = 1
    for i in range(k):
        r *= n - i
        if r > HI:
            return HI
    return r


def clz(x):
    u = u64(x)
    return 64 if u == 0 else 64 - u.bit_length()


def ctz(x):
    u = u64(x)
    return 64 if u == 0 else (u & -u).bit_length() - 1


REF = {
    "i64_abs_diff": lambda a, b: fit(abs(a - b)),
    "i64_gcd": lambda a, b: fit(__import__("math").gcd(a, b)),
    "i64_lcm": lambda a, b: 0 if a == 0 or b == 0 else fit(abs(a * b) // __import__("math").gcd(a, b)),
    "i64_pow": lambda b, e: 0 if e < 0 else (fit(b ** e) if abs(b) < 2 or e < 128 else "TRAP"),
    "i64_div_floor": lambda a, b: "TRAP" if b == 0 else fit(a // b),
    "i64_mod_floor": lambda a, b: "TRAP" if b == 0 else a - (a // b) * b,
    "i64_div_ceil": lambda a, b: "TRAP" if b == 0 else fit(-((-a) // b)),
    "i64_div_round": lambda a, b: "TRAP" if b == 0 else (
        "TRAP" if a == LO or b == LO else
        (lambda q, r: (-1 if (a < 0) != (b < 0) else 1) * (q + (1 if 2 * r >= abs(b) else 0)))(abs(a) // abs(b), abs(a) % abs(b))),
    "i64_isqrt": lambda n: isqrt(n),
    "i64_isqrt_ceil": lambda n: 0 if n <= 0 else (lambda r: r if r * r == n else r + 1)(isqrt(n)),
    "i64_is_perfect_square": lambda n: n >= 0 and isqrt(n) ** 2 == n,
    "i64_cube_root": lambda n: -icbrt(-n) if n < 0 else icbrt(n),
    "i64_log10_floor": lambda n: 0 if n <= 0 else len(str(n)) - 1,
    "i64_log10_ceil": lambda n: 0 if n <= 1 else len(str(n - 1)),
    "i64_is_prime": is_prime,
    "i64_next_prime": lambda n: 2 if n <= 2 else ("TRAP" if n > 9223372036854775783 else next(c for c in range(n, HI + 1) if is_prime(c))),
    "i64_prev_prime": lambda n: 0 if n < 2 else next(c for c in range(n, 1, -1) if is_prime(c)),
    "i64_divisor_count": lambda n: 0 if n <= 0 else __import__("functools").reduce(lambda a, e: a * (e + 1), factor(n).values(), 1),
    "i64_divisor_sum": lambda n: 0 if n <= 0 else fit(__import__("functools").reduce(
        lambda a, pe: a * (pe[0] ** (pe[1] + 1) - 1) // (pe[0] - 1), factor(n).items(), 1)),
    "i64_totient": lambda n: 0 if n <= 0 else __import__("functools").reduce(lambda r, p: r - r // p, factor(n).keys(), n),
    "i64_radical": lambda n: 0 if n <= 0 else __import__("functools").reduce(lambda r, p: r * p, factor(n).keys(), 1),
    "i64_pow_mod": lambda b, e, m: 0 if m <= 1 or e < 0 else pow(b % m, e, m),
    "i64_mod_inverse": lambda a, m: 0 if m <= 1 else (lambda g: 0 if g != 1 else pow(a % m, -1, m))(__import__("math").gcd(a % m, m)),
    "i64_min": lambda a, b: min(a, b),
    "i64_max": lambda a, b: max(a, b),
    "i64_min_3": lambda a, b, c: min(a, b, c),
    "i64_max_3": lambda a, b, c: max(a, b, c),
    "i64_clamp": lambda x, lo, hi: lo if x < lo else (hi if x > hi else x),
    "i64_signum": lambda x: (x > 0) - (x < 0),
    "i64_saturating_add": lambda a, b: sat(a + b),
    "i64_saturating_sub": lambda a, b: sat(a - b),
    "i64_saturating_mul": lambda a, b: sat(a * b),
    "i64_set_bit": lambda x, i: s64(u64(x) | (1 << i)) if 0 <= i < 64 else x,
    "i64_clear_bit": lambda x, i: s64(u64(x) & ~(1 << i)) if 0 <= i < 64 else x,
    "i64_toggle_bit": lambda x, i: s64(u64(x) ^ (1 << i)) if 0 <= i < 64 else x,
    "i64_test_bit": lambda x, i: (0 <= i < 64) and (u64(x) >> i) & 1 == 1,
    "i64_byte_at": lambda x, i: (u64(x) >> (8 * i)) & 0xFF if 0 <= i <= 7 else 0,
    "i64_set_byte": lambda x, i, b: s64((u64(x) & ~(0xFF << (8 * i))) | ((b & 0xFF) << (8 * i))) if 0 <= i <= 7 else x,
    "i64_rotate_left": lambda x, n: s64((u64(x) << (n % 64)) | (u64(x) >> ((64 - n % 64) % 64))) if n % 64 else x,
    "i64_rotate_right": lambda x, n: s64((u64(x) >> (n % 64)) | (u64(x) << ((64 - n % 64) % 64))) if n % 64 else x,
    "i64_bswap": lambda x: s64(int.from_bytes(u64(x).to_bytes(8, "little"), "big")),
    "i64_reverse_bits": lambda x: s64(int(format(u64(x), "064b")[::-1], 2)),
    "i64_leading_zeros": clz,
    "i64_trailing_zeros": ctz,
    "i64_count_set_bits": lambda x: bin(u64(x)).count("1"),
    "i64_parity": lambda x: bin(u64(x)).count("1") & 1,
    "i64_count_leading_ones": lambda x: clz(~x),
    "i64_count_trailing_ones": lambda x: ctz(~x),
    "i64_is_power_of_2": lambda x: x > 0 and x & (x - 1) == 0,
    "i64_next_power_of_2": lambda x: 1 if x <= 1 else ("TRAP" if x > (1 << 62) else 1 << (x - 1).bit_length()),
    "i64_count_digits": lambda x: len(str(abs(x))),
    "i64_factorial": fact_sat,
    "i64_fibonacci": fib_sat,
    "i64_binomial": binom_sat,
    "i64_perm": perm_sat,
    "i64_min_value": lambda: LO,
    "i64_max_value": lambda: HI,
    "i64_safe_div": lambda a, b, f: f if b == 0 else ("TRAP" if a == LO and b == -1 else trunc_div(a, b)),
}


def wrap_ref(fn):
    """Adapt REF entries to the audit's string arguments."""
    def go(*args):
        vals = [eval(a.replace("idi(", "(")) for a in args]
        try:
            r = fn(*vals)
        except (ZeroDivisionError, ValueError, OverflowError):
            return None
        if isinstance(r, bool):
            return "true" if r else "false"
        return r
    return go
