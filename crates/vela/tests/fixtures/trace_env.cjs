process.env.VELA_TRACED = '1';
process.env.VELA_TRACED;
process.env.VELA_ABSENT;
'VELA_TRACED' in process.env;
delete process.env.VELA_TRACED;
Object.keys(process.env);
