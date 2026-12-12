try { require("./nope"); } catch (e) { module.exports = e.message.split(__dirname).join("DIR") + " ; " + e.requireStack.length; }
