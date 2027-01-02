export function First() {
  function repeat() { return <b>λ</b>; }
  return <div title="}">{repeat()}</div>;
}

export function Other() {
  function repeat() { return <i>🍵</i>; }
  return repeat();
}
