fn simple() {
    println!("hello");
}

fn complex(x: i32) -> i32 {
    if x > 0 {
        if x > 10 {
            return x * 2;
        }
        return x;
    } else {
        return 0;
    }
}
