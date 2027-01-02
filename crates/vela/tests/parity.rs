//! Behaviour found to differ from Node and fixed: each fixture's expected value is what
//! Node 26 prints for the same code (`fixtures/parity`), run with and without type
//! evidence.

use std::path::{Path, PathBuf};
use vela::{Options, Rt, Value};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/parity")
        .join(name)
}

#[track_caller]
fn agree(name: &str, expected: &str) {
    for use_type_evidence in [false, true] {
        let mut rt = Rt::new();
        rt.set_options(Options { use_type_evidence });
        let got = rt.run(fixture(name)).map_err(|error| error.to_string());
        assert_eq!(
            got,
            Ok(Value::from(expected)),
            "{name} (types: {use_type_evidence})"
        );
    }
}

/// As [`agree`], with what Node 26 gives in `name`'s `.txt`.
#[track_caller]
fn agree_with_file(name: &str) {
    let expected = std::fs::read_to_string(fixture(name).with_extension("txt")).expect("the fixture's expected value");
    assert!(!expected.trim().is_empty(), "{name} expects nothing, so it would check nothing");
    agree(name, &expected);
}

#[test]
fn array_methods_make_what_species_says() {
    agree_with_file("array_species.mjs");
}

#[test]
fn array_methods_on_changing_arrays_and_proxies() {
    agree_with_file("array_methods.mjs");
}

#[test]
fn array_methods_follow_the_specification_steps() {
    agree_with_file("array_steps.mjs");
}

#[test]
fn calls_between_programs() {
    agree_with_file("program_calls.mjs");
}

#[test]
fn regexp_literals() {
    agree_with_file("regexp_literals.mjs");
}

#[test]
fn direct_calls_of_built_ins() {
    agree_with_file("direct_calls.mjs");
    agree_with_file("direct_calls.cjs");
}

#[test]
fn array_methods_call_for_each_element() {
    agree_with_file("each_element.mjs");
    agree_with_file("each_element.cjs");
}

#[test]
fn every_call_path_agrees() {
    agree_with_file("call_paths.mjs");
    agree_with_file("call_paths.cjs");
}

#[test]
fn caches_see_changes_up_the_chain() {
    agree_with_file("chain_changes.mjs");
    agree_with_file("chain_changes.cjs");
}

#[test]
fn switches_branches_and_locals() {
    agree_with_file("switch_and_locals.mjs");
    agree_with_file("switch_and_locals.cjs");
}

#[test]
fn whole_files() {
    agree_with_file("read_file.mjs");
}

#[test]
fn text_and_date_built_ins_of_the_vm() {
    agree_with_file("native_text.mjs");
    agree_with_file("native_text.cjs");
}

#[test]
fn regexp_calls_from_a_required_file() {
    agree_with_file("regexp_calls.mjs");
}

#[test]
fn json_text_of_either_width() {
    agree_with_file("json_text.mjs");
}

#[test]
fn text_joined_with_each_kind() {
    agree_with_file("concat_kinds.mjs");
}

#[test]
fn defining_freezing_and_arguments() {
    agree_with_file("define_property.mjs");
}

#[test]
fn calls_through_call_apply_and_bind() {
    agree_with_file("redirected_calls.mjs");
}

#[test]
fn sorting_joining_arrays_and_decoding() {
    agree_with_file("sort_concat_decode.mjs");
}

#[test]
fn long_sorts_spread_calls_and_arguments() {
    agree_with_file("calls_and_sorting.cjs");
}

#[test]
fn json_objects() {
    agree_with_file("json_objects.cjs");
}

#[test]
fn replacing_text_and_equality() {
    agree_with_file("replacing_and_equality.cjs");
}

#[test]
fn listing_and_copying_objects() {
    agree_with_file("copied_objects.cjs");
}

#[test]
fn changes_beneath_cached_properties() {
    agree_with_file("cached_changes.mjs");
}

#[test]
fn for_in_visits_names_once() {
    agree_with_file("for_in.mjs");
}

#[test]
fn functions_keep_their_vm_context() {
    agree_with_file("vm_realms.cjs");
}

#[test]
fn function_prototype_is_a_function() {
    agree_with_file("function_prototype.cjs");
}

#[test]
fn sloppy_block_functions_are_vars_too() {
    agree_with_file("annex_b_functions.cjs");
}

#[test]
fn array_callbacks_run_in_the_callers_loop() {
    agree_with_file("array_callbacks.cjs");
}

#[test]
fn script_bindings_on_vm_contexts() {
    agree_with_file("vm_script_bindings.cjs");
}

#[test]
fn integers_are_numbers() {
    agree_with_file("int_numbers.cjs");
}

#[test]
fn constants_held_by_operators() {
    agree_with_file("int_immediates.cjs");
}

#[test]
fn loop_latches() {
    agree_with_file("loop_latches.cjs");
}

#[test]
fn collection_records_are_freed_and_reused() {
    agree_with_file("collection_records.mjs");
}

#[test]
fn set_for_of_walks_or_falls_back() {
    agree_with_file("set_for_of.mjs");
}

#[test]
fn collection_construct_and_weak_methods() {
    agree_with_file("collection_construct.mjs");
}

#[test]
fn collection_delete_copy_and_from_entries() {
    agree_with_file("collection_delete_copy.mjs");
}

#[test]
fn get_or_insert_methods() {
    agree_with_file("get_or_insert.mjs");
}

#[test]
fn conversions_called_as_functions() {
    agree_with_file("conversion_calls.cjs");
}

#[test]
fn objects_as_operands() {
    agree_with_file("operand_conversions.cjs");
    agree_with_file("compare_positions.cjs");
    agree_with_file("string_conversions.cjs");
}

#[test]
fn methods_are_read_before_their_arguments() {
    agree_with_file("method_read_order.cjs");
}

#[test]
fn instanceof_calls_what_a_getter_gives() {
    agree_with_file("has_instance.cjs");
}

#[test]
fn functions_compiled_late_find_renamed_names() {
    agree_with_file("late_names.cjs");
}

#[test]
fn arguments_objects_are_bound_as_declared() {
    agree_with_file("arguments_binding.cjs");
    agree_with_file("arguments_mapped_pattern.cjs");
    agree_with_file("arguments_mapped_function.cjs");
    agree_with_file("arguments_own_name.cjs");
}

#[test]
fn maps_and_sets_find_keys() {
    agree_with_file("collection_index.cjs");
}

#[test]
fn array_from_runs_in_the_vm() {
    agree_with_file("array_from_loop.cjs");
}

#[test]
fn methods_run_while_their_object_is_constructed() {
    agree_with_file("methods_while_constructing.cjs");
    agree_with_file("collection_from.cjs");
}

#[test]
fn process_env_is_no_proxy() {
    agree_with_file("env_object.cjs");
}

#[test]
fn instanceof_with_every_kind_of_class() {
    agree_with_file("instanceof_kinds.cjs");
}

#[test]
fn generators_are_made_and_spread_in_the_vm() {
    agree_with_file("generator_spread.cjs");
    agree_with_file("generator_drain.cjs");
}

#[test]
fn strings_split_and_pad() {
    agree_with_file("split_and_pad.cjs");
    agree_with_file("text_patterns.cjs");
}

#[test]
fn json_text_with_a_property_list() {
    agree_with_file("json_lists.cjs");
    agree_with_file("json_lists_kinds.cjs");
}

#[test]
fn dates_as_operands() {
    agree_with_file("date_operands.cjs");
    agree_with_file("date_operands_patched.cjs");
}

#[test]
fn wasm_buffers_stay_and_errors_keep_their_keys() {
    agree_with_file("wasm_buffers_and_errors.cjs");
}

#[test]
fn names_nothing_declares() {
    agree_with_file("undeclared_globals.cjs");
}

#[test]
fn built_in_iterators_step_in_the_vm() {
    agree_with_file("iterator_steps.cjs");
    agree_with_file("iterator_receivers.cjs");
    agree_with_file("iterator_helper_sources.cjs");
}

#[test]
fn globals_are_properties_programs_may_change() {
    agree_with_file("lazy_globals.cjs");
    agree_with_file("assigned_globals.cjs");
    agree_with_file("frozen_global_object.cjs");
}

#[test]
fn flat_and_flat_map_in_the_vm() {
    agree_with_file("array_flat.cjs");
    agree_with_file("array_flat_map.cjs");
}

#[test]
fn arrays_have_attributes_and_spec_steps() {
    agree_with_file("array_attributes.cjs");
    agree_with_file("array_method_steps.cjs");
    agree_with_file("array_length_values.cjs");
}

#[test]
fn bind_and_construct() {
    agree_with_file("bind.cjs");
    agree_with_file("new_frames.cjs");
    agree_with_file("reflect_construct.cjs");
}

#[test]
fn functions_are_new_each_time() {
    agree_with_file("function_identity.cjs");
}

#[test]
fn bigints_of_every_size() {
    agree_with_file("bigint_operations.cjs");
}

#[test]
fn replace_with_functions() {
    agree_with_file("string_split_replace.cjs");
    agree_with_file("loop_frames.cjs");
}

#[test]
fn array_positions_and_kinds() {
    agree_with_file("array_positions.cjs");
}

#[test]
fn objects_convert_as_operators_and_keys_ask() {
    agree_with_file("object_conversions.cjs");
}

#[test]
fn arrays_see_elements_of_reparented_prototypes() {
    agree_with_file("array_prototype_chain.cjs");
}

#[test]
fn locale_text_and_native_functions() {
    agree_with_file("locale_text.cjs");
}

#[test]
fn with_statement_matches_node() {
    agree_with_file("with_statement.cjs");
    agree_with_file("with_order.cjs");
}

#[test]
fn string_sums_match_node() {
    agree_with_file("string_sums.cjs");
}

#[test]
fn json_text_of_values() {
    agree_with_file("json_layout.cjs");
    agree_with_file("json_plain.cjs");
}

#[test]
fn built_in_slots_are_an_objects_own() {
    agree_with_file("private_slots.cjs");
    agree_with_file("error_to_string.cjs");
    agree_with_file("regexp_compile.cjs");
}

#[test]
fn numbers_from_and_to_text() {
    agree_with_file("number_text.cjs");
}

#[test]
fn date_strings() {
    agree_with_file("date_strings.cjs");
}

#[test]
fn objects_as_keys() {
    agree_with_file("object_keys.cjs");
}

#[test]
fn throws_of_library_functions_in_a_module() {
    agree_with_file("caught_in_module.cjs");
}

#[test]
fn calls_within_calls_an_instruction_makes() {
    agree_with_file("nested_calls.cjs");
}

#[test]
fn arrays_as_text() {
    agree_with_file("array_text.cjs");
    agree_with_file("array_to_string.cjs");
    agree_with_file("array_primitives.cjs");
}

#[test]
fn object_entries_and_values() {
    agree_with_file("object_items.cjs");
}

#[test]
fn collecting_built_ins_define_their_elements() {
    agree_with_file("readonly_index.cjs");
}

#[test]
fn operators_on_arrays() {
    agree_with_file("array_operands.cjs");
}

#[test]
fn operators_on_bigints() {
    agree_with_file("bigint_operators.cjs");
}

#[test]
fn array_from_copies_or_iterates() {
    agree_with_file("array_from.cjs");
}

#[test]
fn collections_find_string_keys_again() {
    agree_with_file("map_string_keys.cjs");
}

#[test]
fn strings_as_computed_keys() {
    agree_with_file("string_keys.cjs");
}

#[cfg(target_arch = "aarch64")]
#[test]
fn math_has_the_digits_of_node() {
    agree_with_file("math_digits.mjs");
}

#[test]
fn math_converts_objects_and_agrees_to_the_last_digit() {
    agree_with_file("math.mjs");
}

#[test]
fn spread_reads_iterators_and_copies_plain_arrays() {
    agree_with_file("spread.mjs");
}

#[test]
fn iterables_spread_or_fall_back() {
    agree_with_file("iterables.mjs");
}

#[test]
fn builtin_iterators_match_node() {
    agree_with_file("builtin_iterators.mjs");
}

#[test]
fn writes_reach_proxies_on_the_chain() {
    agree_with_file("proxy_chain_set.cjs");
}

#[test]
fn what_fast_handlers_leave_to_others() {
    agree_with_file("call_free_handlers.cjs");
}

#[test]
fn stack_lines_seen_before() {
    agree_with_file("stack_lines.cjs");
}

#[test]
fn error_messages_are_v8s() {
    agree_with_file("error_messages.cjs");
    agree_with_file("error_names.mjs");
}

#[test]
fn error_positions() {
    agree_with_file("error_positions.cjs");
    agree_with_file("error_positions2.cjs");
}

#[test]
fn super_runs_once_and_before_this() {
    agree_with_file("super_calls.cjs");
}

#[test]
fn super_property_assignment() {
    agree_with_file("super_assign.mjs");
}

#[test]
fn super_uses_a_home_object() {
    agree_with_file("super_home.mjs");
    agree_with_file("super_home_sloppy.cjs");
}

#[test]
fn super_call_uses_the_active_parent() {
    agree_with_file("super_call_parent.mjs");
    agree_with_file("super_parents.cjs");
}

#[test]
fn generators_bind_parameters_at_the_call() {
    agree_with_file("generator_params.mjs");
    agree_with_file("generator_params_sloppy.cjs");
}

#[test]
fn structured_clone_uses_brands() {
    agree_with_file("structured_clone_brands.mjs");
}

#[test]
fn array_buffer_transfer_moves_bytes() {
    agree_with_file("buffer_transfer.mjs");
}

#[test]
fn namespace_methods_are_not_enumerable() {
    agree_with_file("namespace_descriptors.mjs");
}

#[test]
fn weak_refs_use_brands() {
    agree_with_file("weak_refs.mjs");
}

#[test]
fn v8_serialize_uses_brands() {
    agree_with_file("v8_serialize_brands.cjs");
}

#[test]
fn classes_called_without_new() {
    agree_with_file("class_calls.cjs");
}

#[test]
fn private_fields_through_caches() {
    agree_with_file("private_fields.cjs");
}

#[test]
fn sloppy_functions_see_objects() {
    agree_with_file("sloppy_this.cjs");
}

#[test]
fn writes_to_primitives_run_inherited_setters() {
    agree_with_file("primitive_setters.cjs");
}

#[test]
fn default_constructors_pass_their_arguments_on() {
    agree_with_file("default_constructors.cjs");
}

#[test]
fn iterators_and_texts_the_vm_makes_itself() {
    agree_with_file("direct_iterators.cjs");
}

#[test]
fn constructors_without_frames() {
    agree_with_file("frameless_constructors.cjs");
}

#[test]
fn operator_error_positions() {
    agree_with_file("operator_positions.cjs");
}

#[test]
fn sloppy_arguments_are_the_parameters() {
    agree_with_file("mapped_arguments.cjs");
}

#[test]
fn array_writes_ask_the_prototype_chain() {
    agree_with_file("array_prototype_setters.cjs");
}

#[test]
fn files_that_say_nothing_are_sloppy_commonjs() {
    agree_with_file("sloppy_commonjs.cjs");
}

#[test]
fn remainder_of_integers_and_doubles() {
    agree_with_file("remainder.cjs");
}

#[test]
fn object_literals_define_their_properties() {
    agree_with_file("object_literal_define.cjs");
}

#[test]
fn sloppy_code() {
    agree_with_file("sloppy_code.cjs");
}

#[test]
fn a_modules_own_names_hide_built_ins() {
    agree_with_file("own_names.mjs");
}

#[test]
fn text_in_long_runs() {
    agree_with_file("text_runs.mjs");
}

#[test]
fn symbols_do_not_convert_to_strings() {
    agree_with_file("symbol_to_string.mjs");
}

#[test]
fn numbers_format_with_digits() {
    agree_with_file("number_formats.mjs");
}

#[test]
fn global_this_holds_the_built_ins_and_undeclared_names() {
    // These come with Node's library.
    let web = if cfg!(feature = "node") { "structuredClone+atob+btoa+performance+fetch+crypto+navigator+sessionStorage+" } else { "" };
    agree(
        "global_this.mjs",
        &format!("object | true | function | true | 42 | number | undefined | 43 | ReferenceError: nope is not defined | ReferenceError | global+clearImmediate+setImmediate+clearInterval+clearTimeout+setInterval+setTimeout+queueMicrotask+{web}answer | false | undefined | function"),
    );
    agree("global_read.mjs", "from a string");
}

#[test]
fn for_of_closes_its_iterator_on_a_throw() {
    agree(
        "for_of_close.mjs",
        "a:return caught boom b:return caught first c:return e:return caught TypeError f:return g:return 6",
    );
}

#[test]
fn primitive_wrappers() {
    agree(
        "wrappers.mjs",
        "object object object 6 2 object object object true true b true Symbol.iterator [object BigInt] bigint true",
    );
    agree(
        "wrappers2.mjs",
        "true false [3,\"x\",false,2] [object Number][object String][object Symbol] 5.00fftrue TypeError {}{}{} 0,1 abcd 7 true 10 2",
    );
    agree("booleans.mjs", "true false true true undefined 1.0");
}

#[test]
fn array_pattern_defaults_run_between_steps() {
    agree(
        "pattern_defaults.mjs",
        "next0 defA next1 return 1,5 next0 next1 next2 next3 9,1 1,3 next0 next1 return 7,5 3 7 xb",
    );
}

#[test]
fn template_literals_convert_with_the_string_hint() {
    agree(
        "template_hint.mjs",
        "string default aTb1nullundefined1,2 V TypeError",
    );
}

#[test]
fn a_spread_inside_a_concatenation_keeps_the_typed_copy_valid() {
    // The spread's temporary write widened the left operand mid-expression.
    agree("spread_in_concat.ts", "1:2 2 3");
}

#[test]
fn dynamic_import_and_import_meta() {
    agree(
        "dynamic/main.mjs",
        "start | after call | micro | dep runs | 1Ddefault,xtrue | via then | 3,undefined | ERR_MODULE_NOT_FOUND Cannot find module '/main.mjs | string | true | true | true | true | true | node:fs | node:fs | true | dirname,filename,main,resolve,url |  | true",
    );
}

#[test]
fn a_module_run_on_demand_runs_its_imports_first() {
    agree("dynamic/require_entry.mjs", "leaf+mid");
    agree("dynamic/lazy_deps.mjs", "leaf+mid");
}

#[test]
fn a_top_level_await_waits_for_an_immediate() {
    agree("dynamic/immediate.mjs", "after an immediate");
}

#[test]
fn symbols_convert_through_symbol_prototype_to_primitive() {
    agree("symbol_primitive.mjs", "false,false,true,[Symbol.toPrimitive],1 | Symbol | [object Symbol] | true,true,false,false,false | TypeError | Symbol.prototype [ @@toPrimitive ] requires that 'this' be a Symbol | true");
}

#[test]
fn module_stack_frames_read_as_node_writes_them() {
    // An ES module's frames carry its URL and its top level shows no name; a CommonJS
    // module's code is `Object.<anonymous>` at its path, without Vela's wrappers.
    agree("stack/main.mjs", "    at f (URL:4:23) ;     at URL:6:9 |     at f (URL:4:23) ;     at arrow (URL:5:21) ;     at URL:6:25 |     at URL:6:45 |     at g (FILE:1:23) ;     at Object.<anonymous> (FILE:3:25) |     at Object.<anonymous> (FILE:3:50)");
}

#[test]
fn import_of_a_module_graph_that_awaits() {
    // Run as async module evaluation runs it: each module once, a failure remembered.
    agree(
        "dynamic/tla_main.mjs",
        "leaf start,leaf done,mid 42,fail start | 84 | 42 | RangeError: from a module | from a module | doubled",
    );
    agree("dynamic/tla_shared.mjs", "leaf start,leaf done,mid 42 | 42 | 84");
}

#[test]
fn import_of_a_specifier_pattern() {
    // The loader compiles every file the pattern can name; a string naming none of them
    // is Node's error for a module that is not there.
    agree("dynamic/pattern.mjs", "hello | bonjour | hallo | bonjour | hallo | true | ERR_MODULE_NOT_FOUND | xx.mjs");
}

#[test]
fn class_private_names_static_elements_and_computed_fields() {
    agree("class_features.mjs", "true false | TypeError Cannot read private member #x from an object whose class did not declare it | TypeError | 10,5,#double,function 7 | TypeError Private method '#m' is not writable | TypeError '#g' was defined without a setter | TypeError '#s' was defined without a getter | 12  12 4 | 2 true 0 {} 0 | t | TypeError Cannot initialize #tag twice on the same object | outer1 | 3 9 | 1 2 2 20 | k1,k2,k3,k4,s2,blk,s4,made,i1 | A5 A BA | a b c1 [sy] #p d e | 1 k0 | true Named undefined");
}

#[test]
fn classes_extend_functions_built_ins_and_null() {
    agree("class_extends.mjs", "hi3 true | b | 2 true true true | 2 1 true | TypeError Class extends value 3 is not a constructor or null | TypeError Class extends value does not have valid prototype property 3 | true 12 2 true false 3 [1,2,3] true 0,1,2 | false true | 20 1 | null object true");
}

#[test]
fn functions_convert_to_their_source_text() {
    agree("function_source.mjs", "function f(a, b) { return a + b; } | (x) => x * 2 | m(a) { return a; } | async am() {} | *gen() {} | get g() { return 1; } | [\"c\" + 1]() {} | class K { constructor(x) { this.x = x; } static s() { return 1; } get v() { return 2; } #p() {} } | s() { return 1; } | get v() { return 2; } | function max() { [native code] } | function () { [native code] } | function push() { [native code] } | string | true | true | TypeError | Function.prototype.toString requires that 'this' be a Function");
}

#[test]
fn tagged_templates_and_string_raw() {
    agree("tagged_templates.mjs", "{\"s\":[\"a\",\"b\",\"c\"],\"raw\":[\"a\",\"b\",\"c\"],\"v\":[1,\"x\"],\"frozen\":true,\"arr\":true} | {\"s\":[\"\\nA\"],\"raw\":[\"\\\\n\\\\u{41}\"],\"v\":[],\"frozen\":true,\"arr\":true} | C:\\path\\${1+1}\\n | x1y2z | {\"s\":[null],\"raw\":[\"bad \\\\unicode\"],\"v\":[],\"frozen\":true,\"arr\":true} | true | false | o-5 | in! | <p>HI THERE</p> | 0 | false");
}

#[test]
fn new_target_through_super_and_arrows() {
    agree("new_target.mjs", "true | function | false | undefined | true | true | A | B | C | C:C | abstract | true | false | true | true | true | function | true | true | function | true | true | function | D");
}

#[test]
fn reflect_operations() {
    agree("reflect.mjs", "a,g,s,hidden,Symbol(k) | true | 10 | 70 | true | 5 | false | true | 9 | false | false | true | false | false | true | true | false | false | 5 | t | 4 | Q | true | 3 | 0 | TypeError | Reflect.get called on non-object | TypeError | [object Reflect] | [object Reflect] | object");
}

#[test]
fn greater_than_converts_its_left_operand_first() {
    agree("comparison_order.mjs", "true | ab | true | ab | true | ab | false | ab | 3 | xyxyxyxy | s[object Object]s10 | true | true | true | false | true | false | false | true | true | false | 10");
}

#[test]
fn bound_constructors_has_instance_error_causes_and_lazy_stacks() {
    agree("bound_instanceof_errors.mjs", "1 | 2 | true | true | true | length,name | false | bound F | 1 | 7 | true | true | TypeError | TypeError | 2 | bound bound F | true | true | false | true | false | function | [Symbol.hasInstance] | true | TypeError | number 1 is not a function | [1,\"a\",\"b\",[9,8],2,null,3] | 4 | false | 16 |  | symbol | symbol | Symbol(Symbol.hasInstance) | 42 | stack,message,cause | false | true | stack,message,cause,errors | c | E: m | Error: changed | Error: x | 7 | function | false | true | true | true | Renamed | function | 0 | 5 | 1 | 2 | true");
}

#[test]
fn iterator_helpers_match_node() {
    agree_with_file("iterator_helpers.mjs");
}

#[test]
fn using_declarations_and_disposable_stacks() {
    agree("using.mjs", "body,db,da | SuppressedError | x | SuppressedError | y | body | dy,dx | TypeError | TypeError | ret | df | it,d1,it,d2 | true | false | adopt7,defer,du | true | [object DisposableStack] | ReferenceError | stack,message,error,suppressed | 1 | 2 | msg | 3 | true | gbody,dsyncb,async a | deferA,ds | true | symbol");
}

#[test]
fn top_level_using_keeps_exports_in_place() {
    agree("using_exports/main.mjs", "42 | 2 | 3 | 20 | 1 | 3 | lib 2 3 20 13,disposed");
}

#[test]
fn has_own_converts_object_and_key_in_order() {
    agree(
        "has_own.mjs",
        "true | false | true | true | true | key | true | key | true | false | true | key | Cannot convert undefined or null to object | TypeError | 2 | hasOwn",
    );
}

#[test]
fn what_node_library_code_relies_on() {
    // `String.prototype.slice` as a function, `Error.captureStackTrace`,
    // `Object.getOwnPropertyDescriptors`, object positions converted on the fast paths,
    // and the prelude's own bindings out of a program's reach.
    agree("node_lib_prerequisites.mjs", "slice=el232 ; slice null TypeError: String.prototype.slice called on null or undefined ; fast paths=23|-1|4|false ; captureStackTrace=X: m false ; captureStackTrace bad TypeError: invalid_argument ; stackTraceLimit={\"value\":10,\"writable\":true,\"enumerable\":true,\"configurable\":true} ; descriptors=a,b,Symbol(s) function 0,1,length ; hidden=undefined,undefined,undefined,undefined");
}

#[cfg(feature = "node")]
#[test]
fn node_bootstrap_and_built_in_names() {
    // `process` set up by Node's bootstrap (from the host), `node:internal/*` and names
    // Node does not have refused, and the prototypes that are wrapper objects.
    agree("node_bootstrap.cjs", "process=string,string,string,string,wrappedCwd ; internal ERR_UNKNOWN_BUILTIN_MODULE: No such built-in module: node:internal/constants ; unknown ERR_UNKNOWN_BUILTIN_MODULE: No such built-in module: node:nope ; String.prototype=\"\"00 ; Number.prototype=0 ; Boolean.prototype=false ; primordials=undefinedundefined");
}

#[cfg(feature = "node")]
#[test]
fn node_path_through_require() {
    // Node's lib/path.js, ported: posix and win32, errors from its validators.
    agree("node_path.cjs", "same=true\njoin=[\"/a/c/d\",\".\",\"a/b/\",\"C:\\\\b\"]\nnormalize=[\"/a/c\",\"./\",\"C:\\\\a\\\\c\",\"\\\\\\\\server\\\\share\\\\x\"]\nresolve=[\"/a/c\",\"/y/z\",true]\nrelative=[\"../../c\",\"\",\"..\\\\c\"]\ndirname=[\"/a/b\",\".\",\"/\",\"C:\\\\a\"]\nbasename=[\"b.txt\",\"b\",\"b\",\"y\"]\nextname=[\".c\",\"\",\".\",\"\"]\nparse=[{\"root\":\"/\",\"dir\":\"/home/u\",\"base\":\"file.txt\",\"ext\":\".txt\",\"name\":\"file\"},{\"root\":\"C:\\\\\",\"dir\":\"C:\\\\path\\\\dir\",\"base\":\"file.txt\",\"ext\":\".txt\",\"name\":\"file\"}]\nformat=[\"/a/b.c\",\"/x.y\",\"C:\\\\d\\\\f\"]\nisAbsolute=[true,false,true,true]\nnamespaced=[\"/a\",\"\\\\\\\\?\\\\C:\\\\a\"]\nprops=[\"/\",\":\",\"\\\\\",\";\",\"function\"]\nbad join TypeError ERR_INVALID_ARG_TYPE: The \"path\" argument must be of type string. Received type number (1)\nbad format TypeError ERR_INVALID_ARG_TYPE: The \"pathObject\" argument must be of type object. Received null\nbad basename TypeError ERR_INVALID_ARG_TYPE: The \"suffix\" argument must be of type string. Received type number (2)\nstack=\"TypeError [ERR_INVALID_ARG_TYPE]: The \\\"path\\\" argument must be of type string. Received type number (1)\"");
}

#[cfg(feature = "node")]
#[test]
fn node_library_ignores_patched_builtins() {
    agree("node_patched_builtins.cjs", "[\"/a/c\",\"y\",\".gz\",\"../c\"]");
}

#[cfg(feature = "node")]
#[test]
fn node_path_through_import() {
    agree("node_path_esm.mjs", "true,/,true,object,true,y.z");
}

#[cfg(feature = "node")]
#[test]
fn global_descriptors_match_node() {
    agree_with_file("global_descriptors.mjs");
    agree_with_file("fetch_body_members.cjs");
}

#[cfg(feature = "node")]
#[test]
fn event_classes_match_node() {
    agree_with_file("event_classes.mjs");
    agree_with_file("event_clones.cjs");
}

#[cfg(feature = "node")]
#[test]
fn intl_number_matches_node() {
    agree_with_file("intl_number.mjs");
}

#[cfg(feature = "node")]
#[test]
fn intl_date_matches_node() {
    agree_with_file("intl_date.mjs");
}

#[cfg(feature = "node")]
#[test]
fn intl_date_layouts_match_node() {
    agree_with_file("intl_date_layouts.cjs");
}

#[cfg(feature = "node")]
#[test]
fn intl_rest_matches_node() {
    agree_with_file("intl_rest.mjs");
}

#[test]
fn string_html_methods_match_node() {
    agree_with_file("string_html.cjs");
}

#[cfg(feature = "node")]
#[test]
fn intl_duration_matches_node() {
    agree_with_file("intl_duration.cjs");
}

#[cfg(feature = "node")]
#[test]
fn intl_collation_and_numbers_match_node() {
    agree_with_file("intl_collation.cjs");
    agree_with_file("intl_numbers_written.cjs");
}

#[cfg(feature = "node")]
#[test]
fn dates_follow_the_zone_set() {
    agree_with_file("date_zones_set.cjs");
}

#[cfg(feature = "node")]
#[test]
fn wasm_api_matches_node() {
    agree_with_file("wasm_api.cjs");
}

#[cfg(feature = "node")]
#[test]
fn wasm_exceptions_match_node() {
    agree_with_file("wasm_exceptions.cjs");
}

#[test]
fn errors_and_callback_loops_match_node() {
    agree_with_file("errors_loops.cjs");
}

#[cfg(feature = "node")]
#[test]
fn segments_lists_and_sorting_match_node() {
    agree_with_file("intl_segments.cjs");
    agree_with_file("intl_sort_replace.cjs");
}

#[cfg(feature = "node")]
#[test]
fn web_classes_have_nodes_shapes() {
    agree_with_file("web_shapes.cjs");
    agree_with_file("uint8_base64.cjs");
}

#[test]
fn deletes_and_for_in_match_node() {
    agree_with_file("deletes_and_for_in.cjs");
    agree_with_file("objects_spread.cjs");
    agree_with_file("spread_lead_and_keys.cjs");
}

/// Every operation on every kind of array, and what each refuses.
#[cfg(feature = "node")]
#[test]
fn atomics_match_node() {
    agree_with_file("atomics.cjs");
}

#[test]
fn reflect_set_lets_a_setters_error_through() {
    agree_with_file("reflect_set_errors.cjs");
}

/// What `new URL` and its kin throw, thrown by C++ in Node.
#[cfg(feature = "node")]
#[test]
fn url_errors_match_node() {
    agree_with_file("url_errors.cjs");
}

#[cfg(feature = "node")]
#[test]
fn quota_exceeded_errors_clone_as_nodes() {
    agree_with_file("quota_exceeded_clone.cjs");
}

#[test]
fn well_formed_strings_match_node() {
    agree_with_file("well_formed.cjs");
}

#[test]
fn clones_splits_and_last_spreads_match_node() {
    agree_with_file("clone_and_split.cjs");
    agree_with_file("clone_split_spread.cjs");
}

#[test]
fn string_repeat() {
    agree_with_file("string_repeat.cjs");
}

#[test]
fn numbers_of_few_decimals_to_text() {
    agree_with_file("number_decimals.cjs");
}

#[test]
fn type_checks_of_util() {
    agree_with_file("type_checks.cjs");
}

#[test]
fn instanceof_matches_node() {
    agree_with_file("instance_of_plain.cjs");
}

#[test]
fn template_literals() {
    agree_with_file("templates.cjs");
}
