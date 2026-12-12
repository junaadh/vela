import * as m0 from "./l_kv_ident.cjs";
import * as m1 from "./l_kv_lit.cjs";
import * as m2 from "./l_kv_str.cjs";
import * as m3 from "./l_kv_member.cjs";
import * as m4 from "./l_kv_fn.cjs";
import * as m5 from "./l_method.cjs";
import * as m6 from "./l_getter.cjs";
import * as m7 from "./l_stop.cjs";
import * as m8 from "./l_spread.cjs";
import * as m9 from "./l_define_value.cjs";
import * as m10 from "./l_define_get.cjs";
import * as m11 from "./l_define_get2.cjs";
import * as m12 from "./l_exports_comp.cjs";
import * as m13 from "./l_reexport_whole.cjs";
import * as m14 from "./l_inner.cjs";
import * as m15 from "./l_esbuild.cjs";
import * as m16 from "./q_setter.cjs";
import * as m17 from "./q_bools.cjs";
import * as m18 from "./q_arrow1.cjs";
import * as m19 from "./q_arrowp.cjs";
import * as m20 from "./q_call.cjs";
import * as m21 from "./q_spread_id.cjs";
import * as m22 from "./q_str_method.cjs";
import * as m23 from "./q_clear.cjs";
import * as m24 from "./q_reexp_then_names.cjs";
import * as m25 from "./q_dp_enum_after.cjs";
import * as m26 from "./q_dp_get_ret_member.cjs";
import * as m27 from "./q_dp_get_only.cjs";
import * as m28 from "./q_dp_get_extra.cjs";
import * as m29 from "./q_dp_module.cjs";
import * as m30 from "./q_tslib.cjs";
import * as m31 from "./q_exportStar.cjs";
import * as m32 from "./q_nested_star.cjs";
import * as m33 from "./q_babel.cjs";
import * as m34 from "./q_babel2.cjs";
import * as m35 from "./q_eqeq.cjs";
import * as m36 from "./q_plus_eq.cjs";
import * as m37 from "./q_shadowed.cjs";
import * as m38 from "./q2_req_val.cjs";
import * as m39 from "./q2_ws_val.cjs";
import * as m40 from "./q2_nl_val.cjs";
import * as m41 from "./q2_get_str.cjs";
import * as m42 from "./q2_meth_more.cjs";
import * as m43 from "./q2_spread_ws.cjs";
import * as m44 from "./q2_eqeq_me.cjs";
import * as m45 from "./q2_eq3.cjs";
import * as m46 from "./q2_dp_named_fn.cjs";
import * as m47 from "./q2_dp_this.cjs";
import * as m48 from "./q2_dp_deep.cjs";
import * as m49 from "./q2_dp_trail.cjs";
import * as m50 from "./q2_dp_enum_false.cjs";
import * as m51 from "./q2_babel_not.cjs";
import * as m52 from "./q2_babel_own.cjs";
import * as m53 from "./q2_babel_wild.cjs";
import * as m54 from "./q2_babel_multi.cjs";
import * as m55 from "./q2_star_if.cjs";
import * as m56 from "./q2_star_ws.cjs";
import * as m57 from "./q2_star_seq.cjs";
import * as m58 from "./q2_spread_req_member.cjs";
import * as m59 from "./q2_default_key.cjs";
import * as m60 from "./q2_esc_key.cjs";
import * as m61 from "./q2_ident_esc.cjs";
const out = [
  "l_kv_ident=" + Object.keys(m0).join(","),
  "l_kv_lit=" + Object.keys(m1).join(","),
  "l_kv_str=" + Object.keys(m2).join(","),
  "l_kv_member=" + Object.keys(m3).join(","),
  "l_kv_fn=" + Object.keys(m4).join(","),
  "l_method=" + Object.keys(m5).join(","),
  "l_getter=" + Object.keys(m6).join(","),
  "l_stop=" + Object.keys(m7).join(","),
  "l_spread=" + Object.keys(m8).join(","),
  "l_define_value=" + Object.keys(m9).join(","),
  "l_define_get=" + Object.keys(m10).join(","),
  "l_define_get2=" + Object.keys(m11).join(","),
  "l_exports_comp=" + Object.keys(m12).join(","),
  "l_reexport_whole=" + Object.keys(m13).join(","),
  "l_inner=" + Object.keys(m14).join(","),
  "l_esbuild=" + Object.keys(m15).join(","),
  "q_setter=" + Object.keys(m16).join(","),
  "q_bools=" + Object.keys(m17).join(","),
  "q_arrow1=" + Object.keys(m18).join(","),
  "q_arrowp=" + Object.keys(m19).join(","),
  "q_call=" + Object.keys(m20).join(","),
  "q_spread_id=" + Object.keys(m21).join(","),
  "q_str_method=" + Object.keys(m22).join(","),
  "q_clear=" + Object.keys(m23).join(","),
  "q_reexp_then_names=" + Object.keys(m24).join(","),
  "q_dp_enum_after=" + Object.keys(m25).join(","),
  "q_dp_get_ret_member=" + Object.keys(m26).join(","),
  "q_dp_get_only=" + Object.keys(m27).join(","),
  "q_dp_get_extra=" + Object.keys(m28).join(","),
  "q_dp_module=" + Object.keys(m29).join(","),
  "q_tslib=" + Object.keys(m30).join(","),
  "q_exportStar=" + Object.keys(m31).join(","),
  "q_nested_star=" + Object.keys(m32).join(","),
  "q_babel=" + Object.keys(m33).join(","),
  "q_babel2=" + Object.keys(m34).join(","),
  "q_eqeq=" + Object.keys(m35).join(","),
  "q_plus_eq=" + Object.keys(m36).join(","),
  "q_shadowed=" + Object.keys(m37).join(","),
  "q2_req_val=" + Object.keys(m38).join(","),
  "q2_ws_val=" + Object.keys(m39).join(","),
  "q2_nl_val=" + Object.keys(m40).join(","),
  "q2_get_str=" + Object.keys(m41).join(","),
  "q2_meth_more=" + Object.keys(m42).join(","),
  "q2_spread_ws=" + Object.keys(m43).join(","),
  "q2_eqeq_me=" + Object.keys(m44).join(","),
  "q2_eq3=" + Object.keys(m45).join(","),
  "q2_dp_named_fn=" + Object.keys(m46).join(","),
  "q2_dp_this=" + Object.keys(m47).join(","),
  "q2_dp_deep=" + Object.keys(m48).join(","),
  "q2_dp_trail=" + Object.keys(m49).join(","),
  "q2_dp_enum_false=" + Object.keys(m50).join(","),
  "q2_babel_not=" + Object.keys(m51).join(","),
  "q2_babel_own=" + Object.keys(m52).join(","),
  "q2_babel_wild=" + Object.keys(m53).join(","),
  "q2_babel_multi=" + Object.keys(m54).join(","),
  "q2_star_if=" + Object.keys(m55).join(","),
  "q2_star_ws=" + Object.keys(m56).join(","),
  "q2_star_seq=" + Object.keys(m57).join(","),
  "q2_spread_req_member=" + Object.keys(m58).join(","),
  "q2_default_key=" + Object.keys(m59).join(","),
  "q2_esc_key=" + Object.keys(m60).join(","),
  "q2_ident_esc=" + Object.keys(m61).join(","),
].join(" | ");
out;
