// Built-in classes, compiled into programs whose source mentions `Error` or `try`.
// Its names are globals every module sees unless the module declares its own.

class Error {
  constructor(message) {
    if (message !== undefined) {
      this.message = "" + message;
    }
  }
  toString() {
    const name = this.name === undefined ? "Error" : "" + this.name;
    const message = this.message === undefined ? "" : "" + this.message;
    if (name === "") {
      return message;
    }
    if (message === "") {
      return name;
    }
    return name + ": " + message;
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
