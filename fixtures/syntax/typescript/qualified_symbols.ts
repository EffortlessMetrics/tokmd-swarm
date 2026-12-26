class First { repeat() {} } class Other { repeat() {} }

export function outer() {
  function repeat() {}
  /* 🍵 */ function éclair() {}
}

const decoy = "function ghost() {}";
