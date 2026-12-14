use std::hint::black_box;

const DIGITS: usize = 3000;
const ROUNDS: usize = DIGITS + 21;
const SLOTS: usize = ROUNDS * 10 / 3 + 1;
const MAX_CELLS: usize = 256 * 256;

fn loop_benchmark(mut value: u64) -> u64 {
    for i in 0..100_000_000 {
        value ^= value << 7;
        value ^= value >> 9;
        value = value.wrapping_add(i);
    }
    value
}

fn print_pi() {
    let mut remainder = [2; SLOTS];
    let mut result = Vec::with_capacity(ROUNDS + 2);
    let (mut pending, mut nines) = (0, 0);
    for _ in 0..ROUNDS {
        let mut quotient = 0;
        for (index, value) in remainder.iter_mut().enumerate().rev() {
            let i = index as i32 + 1;
            let x = 10 * *value + quotient * i;
            let divisor = 2 * i - 1;
            *value = x % divisor;
            quotient = x / divisor;
        }
        remainder[0] = quotient % 10;
        quotient /= 10;
        if quotient == 9 {
            nines += 1;
        } else {
            let carry = quotient == 10;
            result.push(b'0' + pending + u8::from(carry));
            while nines > 0 {
                result.push(if carry { b'0' } else { b'9' });
                nines -= 1;
            }
            pending = if carry { 0 } else { quotient as u8 };
        }
    }
    result.push(b'0' + pending);
    println!("{}.{}", result[1] as char, std::str::from_utf8(&result[2..DIGITS + 2]).unwrap());
}

fn maze(width: usize, mut state: u64) -> u64 {
    let cells = width * width;
    let mut grid = [0u8; MAX_CELLS];
    let mut stack = [0; MAX_CELLS];
    grid[0] = 16;
    let mut depth = 1;
    while depth > 0 {
        let cell: usize = stack[depth - 1];
        let x = cell % width;
        let next = [cell.wrapping_sub(1), cell + 1, cell.wrapping_sub(width), cell + width];
        let valid = [x > 0, x + 1 < width, cell >= width, cell + width < cells];
        let mut choices = [0; 4];
        let mut count = 0;
        for d in 0..4 {
            if valid[d] && grid[next[d]] == 0 {
                choices[count] = d;
                count += 1;
            }
        }
        if count == 0 {
            depth -= 1;
            continue;
        }
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let d = choices[(state % count as u64) as usize];
        grid[cell] |= 1 << d;
        grid[next[d]] = 16 | (1 << (d ^ 1));
        stack[depth] = next[d];
        depth += 1;
    }
    grid[..cells].iter().fold(14695981039346656037, |hash, &value| {
        (hash ^ u64::from(value)).wrapping_mul(1099511628211)
    })
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 3 { std::process::exit(2); }
    let seed: u64 = args[2].parse().unwrap();
    if seed == 0 { std::process::exit(2); }
    let mut result = 0u64;
    match args[1].as_str() {
        "p" => { print_pi(); return; }
        "l" => result = loop_benchmark(black_box(seed)),
        mode => {
            let (width, count) = match mode { "m" => (64, 1), "h" => (256, 1), _ => (128, 1000) };
            for i in 0..count {
                result = result.wrapping_mul(33).wrapping_add(maze(width, seed.wrapping_add(i)));
            }
        }
    }
    println!("{result}");
}
