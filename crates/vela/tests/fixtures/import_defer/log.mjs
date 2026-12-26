export const log = (...values) => console.log(...values);
export const t = (name, f) => {
  try {
    console.log(name, f());
  } catch (error) {
    console.log(name, 'threw', error.name, error.message);
  }
};
