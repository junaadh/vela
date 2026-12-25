export const x = 1;
function boom() {
  throw new TypeError('from module');
}
boom();
