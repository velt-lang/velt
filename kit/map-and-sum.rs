use std::{fs::File,os::fd::AsRawFd,time::Instant};
extern "C"{fn mmap(a:*mut u8,l:usize,p:i32,f:i32,fd:i32,o:i64)->*mut u8;fn munmap(a:*mut u8,l:usize)->i32;}
fn mix(a:u64,b:u64)->u64{let m=(a as u128)*(b as u128);(m as u64)^((m>>64) as u64)}
fn sum(b:&[u8])->u64{let(mut x,mut y)=(0x243f6a8885a308d3u64,0x13198a2e03707344u64);let mut c=b.chunks_exact(16);for k in &mut c{let p=u64::from_le_bytes(k[..8].try_into().unwrap());let q=u64::from_le_bytes(k[8..].try_into().unwrap());let t=mix(p^x,0xa4093822299f31d0^q);x=y;y=t;}
 for &z in c.remainder(){x=mix(x^z as u64,0x9e3779b97f4a7c15)} mix(x,y^b.len() as u64)}
fn par(b:&[u8],n:usize)->u64{let c=b.len().div_ceil(n);std::thread::scope(|s|{let h:Vec<_>=b.chunks(c).skip(1).map(|p|s.spawn(move||sum(p))).collect();let f=sum(&b[..c]);h.into_iter().fold(f,|a,h|mix(a^h.join().unwrap(),7|1))})}
fn main(){let p=std::env::args().nth(1).unwrap();let f=File::open(&p).unwrap();let l=f.metadata().unwrap().len() as usize;
 for pop in [0,0x8000]{for n in [1,2,3,4,8]{let mut v:Vec<f64>=(0..15).map(|_|{let t=Instant::now();unsafe{let a=mmap(std::ptr::null_mut(),l,1,2|pop,f.as_raw_fd(),0);std::hint::black_box(par(std::slice::from_raw_parts(a,l),n));let e=t.elapsed().as_secs_f64()*1e3;munmap(a,l);e}}).collect();v.sort_by(|a,b|a.total_cmp(b));println!("map pop={} threads={n} med {:.2} ms",pop!=0,v[7]);}}
 let mut v:Vec<f64>=(0..15).map(|_|{let t=Instant::now();let b=std::fs::read(&p).unwrap();std::hint::black_box(sum(&b));t.elapsed().as_secs_f64()*1e3}).collect();v.sort_by(|a,b|a.total_cmp(b));println!("read+sum {:.2}",v[7]);}
