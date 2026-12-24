//! Ponte privada para CUDA em Linux. A API pública valida todos os tamanhos.
#![cfg(target_os = "linux")]
use std::cell::OnceCell;
use std::ffi::{c_char, c_int, c_void};
use std::ptr::null_mut;
type Ptr = *mut c_void;
type Status = c_int;
type Gemm = unsafe extern "C" fn(
    Ptr,
    i32,
    i32,
    i32,
    i32,
    i32,
    *const f64,
    Ptr,
    i32,
    Ptr,
    i32,
    *const f64,
    Ptr,
    i32,
) -> Status;

#[link(name = "dl")]
extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> Ptr;
    fn dlsym(lib: Ptr, name: *const c_char) -> Ptr;
    fn dlclose(lib: Ptr) -> c_int;
}
struct Library(Ptr);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            dlclose(self.0);
        }
    }
}
impl Library {
    fn open(name: &'static [u8]) -> Option<Self> {
        let p = unsafe { dlopen(name.as_ptr().cast(), 2) };
        if p.is_null() {
            None
        } else {
            Some(Self(p))
        }
    }
}
struct Context {
    handle: Ptr,
    destroy: unsafe extern "C" fn(Ptr) -> Status,
    alloc: unsafe extern "C" fn(*mut Ptr, usize) -> Status,
    free: unsafe extern "C" fn(Ptr) -> Status,
    copy: unsafe extern "C" fn(Ptr, *const c_void, usize, i32) -> Status,
    gemm: Gemm,
    _blas: Library,
    _rt: Library,
}
impl Drop for Context {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.handle);
        }
    }
}
fn check(status: Status) -> Option<()> {
    (status == 0).then_some(())
}
impl Context {
    // As assinaturas abaixo seguem a ABI CUDA Runtime e cuBLAS v2.
    // As bibliotecas permanecem carregadas até a destruição do handle.
    fn load(rt: Library, blas: Library) -> Option<Self> {
        macro_rules! symbol {
            ($lib:ident,$name:literal) => {{
                let ptr = dlsym($lib.0, concat!($name, "\0").as_ptr().cast());
                if ptr.is_null() {
                    return None;
                }
                std::mem::transmute::<Ptr, _>(ptr)
            }};
        }
        unsafe {
            let create: unsafe extern "C" fn(*mut Ptr) -> Status = symbol!(blas, "cublasCreate_v2");
            let destroy = symbol!(blas, "cublasDestroy_v2");
            let alloc = symbol!(rt, "cudaMalloc");
            let free = symbol!(rt, "cudaFree");
            let copy = symbol!(rt, "cudaMemcpy");
            let gemm = symbol!(blas, "cublasDgemm_v2");
            let mut handle = null_mut();
            check(create(&mut handle))?;
            Some(Self {
                handle,
                destroy,
                alloc,
                free,
                copy,
                gemm,
                _blas: blas,
                _rt: rt,
            })
        }
    }
    fn new() -> Option<Self> {
        let versions: [(&[u8], &[u8]); 3] = [
            (b"libcudart.so.13\0", b"libcublas.so.13\0"),
            (b"libcudart.so.12\0", b"libcublas.so.12\0"),
            (b"libcudart.so.11.0\0", b"libcublas.so.11\0"),
        ];
        versions
            .into_iter()
            .find_map(|(rt, blas)| Self::load(Library::open(rt)?, Library::open(blas)?))
    }
    fn buffer(&self, data: &[f64], upload: bool) -> Option<Buffer<'_>> {
        let bytes = std::mem::size_of_val(data);
        let mut p = null_mut();
        unsafe {
            check((self.alloc)(&mut p, bytes))?;
            let buf = Buffer(self, p);
            if upload {
                check((self.copy)(p, data.as_ptr().cast(), bytes, 1))?;
            }
            Some(buf)
        }
    }
}
struct Buffer<'a>(&'a Context, Ptr);
impl Drop for Buffer<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.0.free)(self.1);
        }
    }
}
thread_local! {static CONTEXT:OnceCell<Option<Context>>=const {OnceCell::new()};}

pub fn available() -> bool {
    CONTEXT.with(|slot| slot.get_or_init(Context::new).is_some())
}

pub fn matmul(a: &[f64], b: &[f64], m: usize, k: usize, n: usize) -> Option<Vec<f64>> {
    if m == 0 || k == 0 || n == 0 || a.len() != m.checked_mul(k)? || b.len() != k.checked_mul(n)? {
        return None;
    }
    let len = m.checked_mul(n)?;
    let (m, k, n) = (
        i32::try_from(m).ok()?,
        i32::try_from(k).ok()?,
        i32::try_from(n).ok()?,
    );
    CONTEXT.with(|slot| {
        let ctx = slot.get_or_init(Context::new).as_ref()?;
        let mut out = vec![0.; len];
        let x = ctx.buffer(a, true)?;
        let y = ctx.buffer(b, true)?;
        let z = ctx.buffer(&out, false)?;
        // cuBLAS lê por colunas. Cᵀ = Bᵀ Aᵀ evita duas transposições.
        // As dimensões validadas garantem os limites dos três buffers.
        unsafe {
            check((ctx.gemm)(
                ctx.handle, 0, 0, n, m, k, &1., y.1, n, x.1, k, &0., z.1, n,
            ))?;
            check((ctx.copy)(
                out.as_mut_ptr().cast(),
                z.1,
                std::mem::size_of_val(out.as_slice()),
                2,
            ))?;
        }
        Some(out)
    })
}
