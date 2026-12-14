const log = [];
require("./worker.node")(value => log.push(value.toString("utf8")));
module.exports = log;
