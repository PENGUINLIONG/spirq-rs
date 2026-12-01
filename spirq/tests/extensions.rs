use spirq::{
    prelude::*,
    spirv::{FPEncoding, Op},
    ty::ScalarType,
};

// From spirq/tests, using Vulkan SDK 1.4.363.1:
// glslangValidator -V --target-env vulkan1.3 fixtures/cooperative_matrix.comp \
//   -o fixtures/cooperative_matrix.spv
// spirv-val --target-env vulkan1.3 --scalar-block-layout fixtures/cooperative_matrix.spv
const COOPERATIVE_MATRIX: &[u8] = include_bytes!("fixtures/cooperative_matrix.spv");

#[test]
fn cooperative_matrix_resources() {
    for all_resources in [false, true] {
        let entries = ReflectConfig::new()
            .spv(COOPERATIVE_MATRIX)
            .ref_all_rscs(all_resources)
            .reflect()
            .unwrap();
        let [entry] = entries.as_slice() else {
            panic!("expected one entry point, got {:?}", entries);
        };
        assert_eq!(entry.name, "main");
        assert_eq!(entry.exec_model, ExecutionModel::GLCompute);

        let vars = entry.vars.as_slice();
        let ty = vars
            .iter()
            .find_map(|var| match var {
                Variable::PushConstant { ty, .. } => Some(ty),
                _ => None,
            })
            .expect("expected push constant");
        let members = &ty.as_struct().unwrap().members;
        assert_eq!(ty.nbyte(), Some(28));
        assert_eq!(members[1].offset, Some(8));
        assert!(members[1].ty.is_device_address() || members[1].ty.is_device_pointer());
        assert_eq!(members[1].ty.nbyte(), Some(8));
        assert_eq!(members[2].offset, Some(16));
        assert_eq!(members[2].ty.nbyte(), Some(12));

        assert_storage_buffer(vars, 3, AccessType::ReadOnly);
        assert_storage_buffer(vars, 5, AccessType::ReadOnly);
        assert_storage_buffer(vars, 6, AccessType::ReadOnly);
        let output_ty = assert_storage_buffer(vars, 4, AccessType::WriteOnly);
        assert_eq!(
            vars.len(),
            5,
            "expected a push constant and four descriptors"
        );
        let fields = &output_ty.as_struct().unwrap().members;
        let array = fields[0].ty.as_array().unwrap();
        assert_eq!(array.stride, Some(1));
        assert_eq!(array.nelement, Some(256));
        assert_eq!(
            array.element_ty.as_scalar(),
            Some(&ScalarType::EncodedFloat {
                bits: 8,
                encoding: FPEncoding::Float8E4M3EXT,
            })
        );
        assert_eq!(fields[1].offset, Some(256));
        assert_eq!(
            fields[1].ty.as_scalar(),
            Some(&ScalarType::EncodedFloat {
                bits: 8,
                encoding: FPEncoding::Float8E5M2EXT,
            })
        );
        assert_eq!(output_ty.nbyte(), Some(257));
    }
}

fn assert_storage_buffer(vars: &[Variable], binding: u32, access: AccessType) -> &Type {
    let (desc_ty, nbind, ty) = vars
        .iter()
        .find_map(|var| match var {
            Variable::Descriptor {
                desc_bind,
                desc_ty,
                nbind,
                ty,
                ..
            } if desc_bind.into_inner() == (2, binding) => Some((desc_ty, nbind, ty)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected descriptor at set 2, binding {}", binding));
    assert_eq!(*desc_ty, DescriptorType::StorageBuffer(access));
    assert_eq!(*nbind, 1);
    ty
}

#[test]
fn malformed_spirv_returns_errors() {
    for bytes in [
        &[][..],
        &COOPERATIVE_MATRIX[..16],
        &COOPERATIVE_MATRIX[..COOPERATIVE_MATRIX.len() - 1],
    ] {
        let binary = SpirvBinary::from(bytes);
        assert!(binary.header().is_none());
        assert!(ReflectConfig::new().spv(binary).reflect().is_err());
    }

    let mut words = SpirvBinary::from(COOPERATIVE_MATRIX).into_words();
    for (word, error) in [
        (Op::Nop as u32, "instruction length is zero"),
        ((2 << 16) | Op::Nop as u32, "instruction is truncated"),
        ((1 << 16) | u16::MAX as u32, "unknown SPIR-V opcode"),
    ] {
        words.push(word);
        let err = ReflectConfig::new()
            .spv(words.as_slice())
            .reflect()
            .unwrap_err();
        assert!(err.to_string().contains(error), "{}", err);
        words.pop();
    }

    words[0] = 0;
    let err = ReflectConfig::new().spv(words).reflect().unwrap_err();
    assert_eq!(err.to_string(), "invalid SPIR-V magic number");
}

#[test]
fn reflect_big_endian_spirv() {
    let big_endian = SpirvBinary::from(COOPERATIVE_MATRIX)
        .words()
        .iter()
        .flat_map(|word| word.to_be_bytes())
        .collect::<Vec<_>>();
    let little = ReflectConfig::new()
        .spv(COOPERATIVE_MATRIX)
        .reflect()
        .unwrap();
    let big = ReflectConfig::new().spv(big_endian).reflect().unwrap();
    assert_eq!(little, big);
}

#[test]
fn encoded_float_constant_retains_literal_bits() {
    let encoding = FPEncoding::Float8E5M2EXT;
    let ty = Type::Scalar(ScalarType::EncodedFloat { bits: 8, encoding });
    let value = ConstantValue::from(&[0x3c_u32][..]).to_typed(&ty).unwrap();
    assert!(matches!(
        &value,
        ConstantValue::EncodedFloat { encoding: actual, .. } if *actual == encoding
    ));
    assert_eq!(value.to_typeless().unwrap().as_ref(), &[0x3c]);
}
