| session | candidate | n | median ms | min | max | sd/mean | load1 min-max |
|---|---|---:|---:|---:|---:|---:|---|
| home-cold | stock | 10 | 1378.5 | 1297.2 | 1413.5 | 2.1% | 3.99-4.87 |
| home-cold | adb2 | 10 | 1142.5 | 1113.1 | 1202.6 | 2.7% | 3.99-4.87 |
| home-cold | stock_again | 10 | 1379.7 | 1320.7 | 1436.7 | 2.3% | 3.99-4.87 |
| home-warm | stock | 12 | 1371.4 | 1287.0 | 1399.4 | 2.3% | 4.55-7.59 |
| home-warm | adb2 | 12 | 875.8 | 835.4 | 960.6 | 4.0% | 4.55-7.59 |
| home-warm | pipe | 12 | 775.5 | 692.0 | 792.0 | 4.1% | 4.55-7.59 |
| home-warm | stock_again | 12 | 1365.7 | 1335.5 | 1394.8 | 1.3% | 4.55-7.59 |
| settings-cold | stock | 10 | 872.2 | 805.2 | 899.5 | 3.2% | 4.29-6.67 |
| settings-cold | adb2 | 10 | 1103.0 | 1040.7 | 1174.4 | 3.0% | 4.29-6.67 |
| settings-cold | stock_again | 10 | 873.8 | 866.3 | 889.9 | 0.7% | 4.29-6.67 |
| settings-warm | stock | 12 | 878.5 | 842.5 | 898.6 | 1.5% | 3.47-4.23 |
| settings-warm | adb2 | 12 | 799.3 | 756.7 | 864.5 | 4.0% | 3.47-4.23 |
| settings-warm | pipe | 12 | 686.9 | 613.6 | 708.5 | 4.5% | 3.47-4.23 |
| settings-warm | stock_again | 12 | 881.2 | 820.6 | 897.0 | 2.6% | 3.47-4.23 |

- home-cold: stock/adb2 ratio of medians 1.21x (median of per-round ratios 1.20x); stock drift +0.1%; invalid rows 0; pixels {'rounds': 10, 'control_identical': 10, 'adb2_identical_to_adjacent_stock': 9, 'adb2_differs_with_valid_control': [5], 'negative_control_diff_pixels': 1, 'pipe_identical': 0}
- home-warm: stock/adb2 ratio of medians 1.57x (median of per-round ratios 1.56x); stock drift -0.4%; adb2 - pipe 100.2 ms; pipe ratio 1.77x; invalid rows 0; pixels {'rounds': 12, 'control_identical': 11, 'adb2_identical_to_adjacent_stock': 12, 'adb2_differs_with_valid_control': [], 'negative_control_diff_pixels': 1, 'pipe_identical': 11}
- settings-cold: stock/adb2 ratio of medians 0.79x (median of per-round ratios 0.79x); stock drift +0.2%; invalid rows 0; pixels {'rounds': 10, 'control_identical': 9, 'adb2_identical_to_adjacent_stock': 10, 'adb2_differs_with_valid_control': [], 'negative_control_diff_pixels': 1, 'pipe_identical': 0}
- settings-warm: stock/adb2 ratio of medians 1.10x (median of per-round ratios 1.10x); stock drift +0.3%; adb2 - pipe 112.4 ms; pipe ratio 1.28x; invalid rows 0; pixels {'rounds': 12, 'control_identical': 12, 'adb2_identical_to_adjacent_stock': 12, 'adb2_differs_with_valid_control': [], 'negative_control_diff_pixels': 1, 'pipe_identical': 12}
