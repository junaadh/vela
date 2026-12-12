module.exports = [module.id.split("/").pop(), require.main === module, require.main.id, module.parent.id].join(",");
