
# Sparse Voxel 64Tree

This is a library for handling Sparse Voxel 64Trees (or contrees).
Its fairly easy to use,

---
## Init a 64Tree
```
let 64tree = Sparse64Tree::new();

```

From there you can insert nodes:
```
let color = [25, 32, 4];
let depth = 4;
let x = 6;
let y = 3;
let z = 2;
tree.insert(x, y, z, depth, color);
```
Or you could import a voxel model:
```
add_vox_to_tree(file_path, depth, offsetx, offsety, offsetz, &mut tree);
```

If you want to upload to the gpu:
```
pub struct GpuNode64 {
    pub child_mask_low: u32,
    pub child_mask_high: u32,
    pub child_ptr_and_leaf: u32,
    pub _padding: u32,
    pub color: [f32; 3],
    pub _padding2: u32, // For 16-byte alignment.
}

```
and:
```
let gputree = Tree64GpuManager::new(&device, &contree);

```


## Features

- Modifying a 64tree with good speeds.
- support for .vox model loading
- GPU tracing support


## Roadmap
- Faster speeds.


## Screenshots

![App Screenshot](https://private-user-images.githubusercontent.com/112782466/420955426-d1fa7fc6-ffaf-416e-ab25-80457dd91aa4.png?jwt=eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJnaXRodWIuY29tIiwiYXVkIjoicmF3LmdpdGh1YnVzZXJjb250ZW50LmNvbSIsImtleSI6ImtleTUiLCJleHAiOjE3NDE5NzY1ODYsIm5iZiI6MTc0MTk3NjI4NiwicGF0aCI6Ii8xMTI3ODI0NjYvNDIwOTU1NDI2LWQxZmE3ZmM2LWZmYWYtNDE2ZS1hYjI1LTgwNDU3ZGQ5MWFhNC5wbmc_WC1BbXotQWxnb3JpdGhtPUFXUzQtSE1BQy1TSEEyNTYmWC1BbXotQ3JlZGVudGlhbD1BS0lBVkNPRFlMU0E1M1BRSzRaQSUyRjIwMjUwMzE0JTJGdXMtZWFzdC0xJTJGczMlMkZhd3M0X3JlcXVlc3QmWC1BbXotRGF0ZT0yMDI1MDMxNFQxODE4MDZaJlgtQW16LUV4cGlyZXM9MzAwJlgtQW16LVNpZ25hdHVyZT0zYTU3NjVkZjQ2N2NmZmYzZDUxOGEzNjRlYjFiOTRjOWM3ZWQyYWQ1YWJkYTdiNzcwYzFmMDQzNWUzMjAwMmYxJlgtQW16LVNpZ25lZEhlYWRlcnM9aG9zdCJ9.ElT68RbsKKCXDy_9kC_N7x_Aw4XU8R9PINt7O0Vz4qw)


## Documentation

[None Yet](https://Cool_url.com)


## License

[MIT](https://choosealicense.com/licenses/mit/)


## Demo

Its currently used in my [Lepton Engine](https://github.com/MountainLabz/Lepton)

