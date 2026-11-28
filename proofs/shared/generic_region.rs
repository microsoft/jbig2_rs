use vstd::prelude::*;

verus! {

pub(super) proof fn generic_template_runtime_facts(
    template: super::GenericTemplate,
)
    ensures
        10 <= super::generic_region_spec::generic_context_bits(template),
        super::generic_region_spec::generic_context_bits(template) <= 16,
        super::generic_region_spec::generic_sltp_context(template)
            < super::generic_region_spec::pow2(
                super::generic_region_spec::generic_context_bits(template),
            ),
{
    super::generic_region_properties::all_generic_templates_have_bounded_sltp(
        template,
    );
    match template {
        super::GenericTemplate::Template0 => {},
        super::GenericTemplate::Template1 => {},
        super::GenericTemplate::Template2 => {},
        super::GenericTemplate::Template3 => {},
    }
}

pub(super) proof fn refinement_template_runtime_facts(
    template: super::RefinementTemplate,
)
    ensures
        10 <= super::generic_region_spec::refinement_context_bits(template),
        super::generic_region_spec::refinement_context_bits(template) <= 13,
        super::generic_region_spec::refinement_sltp_context(template)
            < super::generic_region_spec::pow2(
                super::generic_region_spec::refinement_context_bits(template),
            ),
{
    super::generic_region_properties::all_refinement_templates_have_bounded_sltp(
        template,
    );
    match template {
        super::RefinementTemplate::Template0 => {},
        super::RefinementTemplate::Template1 => {},
    }
}

pub(super) proof fn context_mask_bounds()
    ensures
        forall|v: usize| (v & 0x07usize) < 8usize,
        forall|v: usize| (v & 0x0fusize) < 16usize,
        forall|v: usize| (v & 0x1fusize) < 32usize,
        forall|v: usize| (v & 0x3fusize) < 64usize,
        forall|v: usize| (v & 0x7fusize) < 128usize,
        forall|v: usize, mask: usize| (v & mask) <= mask,
{
    assert(forall|v: usize| (v & 0x07usize) < 8usize) by (bit_vector);
    assert(forall|v: usize| (v & 0x0fusize) < 16usize) by (bit_vector);
    assert(forall|v: usize| (v & 0x1fusize) < 32usize) by (bit_vector);
    assert(forall|v: usize| (v & 0x3fusize) < 64usize) by (bit_vector);
    assert(forall|v: usize| (v & 0x7fusize) < 128usize) by (bit_vector);
    assert(forall|v: usize, mask: usize| (v & mask) <= mask) by (bit_vector);
}

pub(super) proof fn context_pow2_bounds()
    ensures
        0usize < (1usize << 0usize),
        (1usize << 1usize) == 2usize,
        (1usize << 2usize) == 4usize,
        (1usize << 3usize) == 8usize,
        (1usize << 4usize) == 16usize,
        (1usize << 5usize) == 32usize,
        (1usize << 6usize) == 64usize,
        (1usize << 7usize) == 128usize,
        (1usize << 8usize) == 256usize,
        (1usize << 10usize) == 1024usize,
        (1usize << 13usize) == 8192usize,
        (1usize << 16usize) == 65536usize,
{
    assert(0usize < (1usize << 0usize)) by (bit_vector);
    assert((1usize << 1usize) == 2usize) by (bit_vector);
    assert((1usize << 2usize) == 4usize) by (bit_vector);
    assert((1usize << 3usize) == 8usize) by (bit_vector);
    assert((1usize << 4usize) == 16usize) by (bit_vector);
    assert((1usize << 5usize) == 32usize) by (bit_vector);
    assert((1usize << 6usize) == 64usize) by (bit_vector);
    assert((1usize << 7usize) == 128usize) by (bit_vector);
    assert((1usize << 8usize) == 256usize) by (bit_vector);
    assert((1usize << 10usize) == 1024usize) by (bit_vector);
    assert((1usize << 13usize) == 8192usize) by (bit_vector);
    assert((1usize << 16usize) == 65536usize) by (bit_vector);
}

pub(super) proof fn context_shift_or_bound(c: usize, i: usize, bit: usize)
    requires
        i < 16usize,
        c < (1usize << i),
        bit <= 1usize,
    ensures
        ((c << 1usize) | bit) < (1usize << (i + 1usize)),
        i < 8usize ==> ((((c * 2) as usize) | bit) < (1usize << (i + 1usize))
            && c * 2 <= usize::MAX),
{
    assert(((c << 1usize) | bit) < (1usize << (i + 1usize))) by (bit_vector)
        requires i < 16usize, c < (1usize << i), bit <= 1usize;
    if i < 8usize {
        assert((c << 1usize) == ((c * 2) as usize)) by (bit_vector)
            requires i < 8usize, c < (1usize << i);
        assert((1usize << 8usize) == 256usize) by (bit_vector);
        assert(c < 256usize) by (bit_vector)
            requires i < 8usize, c < (1usize << i);
    }
}

pub(super) proof fn generic_descriptor_bounds(
    top: usize,
    previous: usize,
    history: usize,
    a4: usize,
    a3: usize,
    a2: usize,
    a1: usize,
)
    ensures
        (top < 32usize && previous < 128usize) ==>
            ((top << 11usize) | (previous << 4usize) | (history & 0x0fusize)) < 65536usize,
        (top < 8usize && previous < 32usize && a4 <= 1usize && a3 <= 1usize && a2 <= 1usize && a1 <= 1usize) ==>
            (((((((((a4 << 3usize) | top) << 1usize) | a3) << 1usize) | a2) << 5usize)
                | previous) << 1usize | a1) << 4usize | (history & 0x0fusize) < 65536usize,
        (top < 16usize && previous < 64usize) ==>
            ((top << 9usize) | (previous << 3usize) | (history & 0x07usize)) < 8192usize,
        (top < 16usize && previous < 32usize && a1 <= 1usize) ==>
            ((((top << 5usize) | previous) << 4usize) | (a1 << 3usize) | (history & 0x07usize)) < 8192usize,
        (top < 8usize && previous < 32usize) ==>
            ((top << 7usize) | (previous << 2usize) | (history & 0x03usize)) < 1024usize,
        (top < 8usize && previous < 16usize && a1 <= 1usize) ==>
            ((((top << 4usize) | previous) << 3usize) | (a1 << 2usize) | (history & 0x03usize)) < 1024usize,
        (previous < 64usize) ==>
            ((previous << 4usize) | (history & 0x0fusize)) < 1024usize,
        (previous < 32usize && a1 <= 1usize) ==>
            ((previous << 5usize) | (a1 << 4usize) | (history & 0x0fusize)) < 1024usize,
{
    assert((top < 32usize && previous < 128usize) ==>
        ((top << 11usize) | (previous << 4usize) | (history & 0x0fusize)) < 65536usize) by (bit_vector);
    assert((top < 8usize && previous < 32usize && a4 <= 1usize && a3 <= 1usize && a2 <= 1usize && a1 <= 1usize) ==>
        (((((((((a4 << 3usize) | top) << 1usize) | a3) << 1usize) | a2) << 5usize)
            | previous) << 1usize | a1) << 4usize | (history & 0x0fusize) < 65536usize) by (bit_vector);
    assert((top < 16usize && previous < 64usize) ==>
        ((top << 9usize) | (previous << 3usize) | (history & 0x07usize)) < 8192usize) by (bit_vector);
    assert((top < 16usize && previous < 32usize && a1 <= 1usize) ==>
        ((((top << 5usize) | previous) << 4usize) | (a1 << 3usize) | (history & 0x07usize)) < 8192usize) by (bit_vector);
    assert((top < 8usize && previous < 32usize) ==>
        ((top << 7usize) | (previous << 2usize) | (history & 0x03usize)) < 1024usize) by (bit_vector);
    assert((top < 8usize && previous < 16usize && a1 <= 1usize) ==>
        ((((top << 4usize) | previous) << 3usize) | (a1 << 2usize) | (history & 0x03usize)) < 1024usize) by (bit_vector);
    assert((previous < 64usize) ==>
        ((previous << 4usize) | (history & 0x0fusize)) < 1024usize) by (bit_vector);
    assert((previous < 32usize && a1 <= 1usize) ==>
        ((previous << 5usize) | (a1 << 4usize) | (history & 0x0fusize)) < 1024usize) by (bit_vector);
}

}
