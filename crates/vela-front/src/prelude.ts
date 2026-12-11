// Built-in classes, compiled into programs whose source mentions `Error` or `try`.
// Its classes are globals every module sees unless the module declares its own.
// Its functions are not: they stay private to the prelude.

// "Name: message", as `Error.prototype.toString` gives it.
function describe(error) {
  const name = error.name === undefined ? "Error" : "" + error.name;
  const message = error.message === undefined ? "" : "" + error.message;
  if (name === "") {
    return message;
  }
  if (message === "") {
    return name;
  }
  return name + ": " + message;
}

class Error {
  constructor(message) {
    if (message !== undefined) {
      this.message = "" + message;
    }
    // Where the error was made: the frames below the constructors.
    this.stack = describe(this) + __vela_stack();
  }
  toString() {
    return describe(this);
  }
}
Error.prototype.name = "Error";
Error.prototype.message = "";

class TypeError extends Error {}
TypeError.prototype.name = "TypeError";

class RangeError extends Error {}
RangeError.prototype.name = "RangeError";

class ReferenceError extends Error {}
ReferenceError.prototype.name = "ReferenceError";

class SyntaxError extends Error {}
SyntaxError.prototype.name = "SyntaxError";

__vela_error_classes(Error, TypeError, RangeError, ReferenceError);
